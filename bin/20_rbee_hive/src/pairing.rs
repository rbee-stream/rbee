//! Pairing: how a website gets a token for this hive
//!
//! The hive prints a one-time code. `POST /v1/pair` trades it for a token, which the website sends with every request
//! from then on. `DELETE /v1/pair` revokes the token it is sent with.

use anyhow::Result;
use axum::{
    extract::State,
    http::{header, HeaderMap, StatusCode},
    response::Response,
    routing::{get, post},
    Json, Router,
};
use rand::{rand_core::UnwrapErr, rngs::SysRng, RngExt};
use rbee_contract::{AccessCode, ErrorCode, JobError, PairCode, PairRequest, Paired, Refusal};
use rbee_daemon::{read_kept, write_private, Access};
use rbee_jobs::{bearer, hex, new_secret, refusal, same_secret, Body};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, RwLock};

/// Failed pairing attempts allowed before the code is replaced
const MAX_FAILED_ATTEMPTS: u32 = 10;

/// Letters of a pairing code: no 0/O, 1/I/L
const CODE_ALPHABET: &[u8] = b"ABCDEFGHJKMNPQRSTUVWXYZ23456789";
const CODE_LEN: usize = 8;

struct PairingCode {
    code: String,
    failures: u32,
}

impl PairingCode {
    fn new() -> Self {
        let mut rng = UnwrapErr(SysRng);
        let letter = |_| CODE_ALPHABET[rng.random_range(0..CODE_ALPHABET.len())] as char;
        Self { code: (0..CODE_LEN).map(letter).collect(), failures: 0 }
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct TokenFile {
    tokens: Vec<StoredToken>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct StoredToken {
    /// Hex SHA-256 of the token
    sha256: String,
    /// Origin that paired, if any
    origin: Option<String>,
    created_at: String,
}

/// The current code, and the tokens that this hive gave out
pub(crate) struct Pairing {
    code: Mutex<PairingCode>,
    tokens: RwLock<Vec<StoredToken>>,
    file: PathBuf,
}

impl Pairing {
    /// A new code, and the tokens stored in `file`
    pub(crate) fn load(file: PathBuf) -> Result<Self> {
        let tokens = read_kept::<TokenFile>(&file)?.unwrap_or_default().tokens;
        Ok(Self { code: Mutex::new(PairingCode::new()), tokens: RwLock::new(tokens), file })
    }

    /// The code as people read it: `XXXX-XXXX`
    pub(crate) fn code(&self) -> String {
        let code = &self.code.lock().expect("pairing code lock").code;
        format!("{}-{}", &code[..CODE_LEN / 2], &code[CODE_LEN / 2..])
    }

    /// Print the code on stderr. A pairing does not fail when that can not be written.
    pub(crate) fn announce_code(&self) {
        let _ = writeln!(
            std::io::stderr(),
            "\n🔑 [HIVE] Pairing code: {}\n   Enter it on https://rbee.stream to connect this machine.\n   \
             (one-time; a new code is printed after each pairing)\n",
            self.code()
        );
    }

    /// The token for a valid code. The code is replaced after that, and after too many wrong ones. It stays when the
    /// token can not be saved.
    fn pair(&self, code: &str, origin: Option<String>) -> Result<Option<String>> {
        let typed: String = code.chars().filter(char::is_ascii_alphanumeric).collect();
        let mut current = self.code.lock().expect("pairing code lock");
        if !same_secret(&typed.to_ascii_uppercase(), &current.code) {
            current.failures += 1;
            if current.failures >= MAX_FAILED_ATTEMPTS {
                *current = PairingCode::new();
                drop(current);
                tracing::warn!("Too many wrong pairing codes; the code was replaced");
                self.announce_code();
            }
            return Ok(None);
        }

        let token = format!("rbee_{}", new_secret());
        let created_at = chrono::Utc::now().to_rfc3339();
        let mut tokens = self.tokens.write().expect("token lock");
        let mut with_it = tokens.clone();
        with_it.push(StoredToken { sha256: sha256_hex(&token), origin, created_at });
        self.replace(&mut tokens, with_it)?;
        drop(tokens);
        *current = PairingCode::new();
        drop(current);
        tracing::info!("A browser was paired");
        self.announce_code();
        Ok(Some(token))
    }

    /// Whether this hive gave out `token` and did not revoke it
    pub(crate) fn verify(&self, token: &str) -> bool {
        let hash = sha256_hex(token);
        self.tokens.read().expect("token lock").iter().any(|stored| stored.sha256 == hash)
    }

    /// Whether `token` was one to revoke. It stays valid when that can not be saved, so that its owner can try again:
    /// after a restart it would be valid anyway.
    fn revoke(&self, token: &str) -> Result<bool> {
        let hash = sha256_hex(token);
        let mut tokens = self.tokens.write().expect("token lock");
        let without_it: Vec<StoredToken> = tokens.iter().filter(|stored| stored.sha256 != hash).cloned().collect();
        if without_it.len() == tokens.len() {
            return Ok(false);
        }
        self.replace(&mut tokens, without_it)?;
        Ok(true)
    }

    /// Change the tokens, first in the file.
    fn replace(&self, tokens: &mut Vec<StoredToken>, new: Vec<StoredToken>) -> Result<()> {
        let file = TokenFile { tokens: new };
        write_private(&self.file, &serde_json::to_string_pretty(&file)?)?;
        *tokens = file.tokens;
        Ok(())
    }
}

fn not_saved(error: anyhow::Error) -> Response {
    tracing::error!("The paired browsers can not be saved: {error:#}");
    refusal(JobError::new(ErrorCode::Internal, format!("The hive could not save this. {error:#}")))
}

/// `/v1/pair`, which is outside the access rule, and `/v1/pair/code`
pub(crate) fn routes(pairing: Arc<Pairing>, access: Access) -> Router {
    Router::new()
        .route("/v1/pair", post(pair).delete(unpair))
        .route("/v1/pair/code", get(code))
        .with_state((pairing, access))
}

type PairState = State<(Arc<Pairing>, Access)>;

async fn pair(
    State((pairing, access)): PairState,
    headers: HeaderMap,
    Body(PairRequest { code }): Body<PairRequest>,
) -> Result<Json<Paired>, Response> {
    access.check_origin(&headers)?;
    let origin = headers.get(header::ORIGIN).and_then(|origin| origin.to_str().ok()).map(str::to_string);
    let token = pairing.pair(&code, origin).map_err(not_saved)?.ok_or_else(|| {
        let message = "That pairing code is wrong or was already used. Check the code the hive printed.";
        refusal(Refusal::new(AccessCode::InvalidCode, message))
    })?;
    Ok(Json(Paired { token, token_type: "Bearer".into(), hive_id: rbee_daemon::hostname() }))
}

async fn unpair(State((pairing, access)): PairState, headers: HeaderMap) -> Result<StatusCode, Response> {
    access.check_origin(&headers)?;
    let revoked = bearer(&headers).map(|token| pairing.revoke(token)).transpose().map_err(not_saved)?;
    match revoked {
        Some(true) => Ok(StatusCode::NO_CONTENT),
        _ => Err(refusal(Refusal::new(AccessCode::InvalidToken, "No valid pairing token was sent."))),
    }
}

async fn code(State((pairing, access)): PairState, headers: HeaderMap) -> Result<Json<PairCode>, Response> {
    access.refuse_websites(&headers)?;
    let paired_tokens = pairing.tokens.read().expect("token lock").len();
    Ok(Json(PairCode { code: pairing.code(), paired_tokens }))
}

fn sha256_hex(text: &str) -> String {
    hex(Sha256::digest(text))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn pairing(dir: &tempfile::TempDir) -> Pairing {
        Pairing::load(dir.path().join("rbee/hive-tokens.json")).unwrap()
    }

    #[test]
    fn pairing_gives_a_token_and_replaces_the_code() {
        let dir = tempfile::tempdir().unwrap();
        let pairing = pairing(&dir);
        let code = pairing.code();
        assert_eq!(code.len(), CODE_LEN + 1);

        let token = pairing.pair(&code.to_lowercase(), None).unwrap().unwrap();
        assert!(token.starts_with("rbee_"));
        assert!(pairing.verify(&token));
        assert!(!pairing.verify("rbee_nope"));

        assert_ne!(pairing.code(), code);
        assert_eq!(pairing.pair(&code, None).unwrap(), None);

        assert!(pairing.revoke(&token).unwrap());
        assert!(!pairing.verify(&token));
    }

    #[test]
    fn too_many_wrong_codes_replace_the_code() {
        let dir = tempfile::tempdir().unwrap();
        let pairing = pairing(&dir);
        let code = pairing.code();
        for _ in 0..MAX_FAILED_ATTEMPTS {
            assert_eq!(pairing.code(), code);
            assert_eq!(pairing.pair("AAAA-AAAA", None).unwrap(), None);
        }
        assert_ne!(pairing.code(), code);
    }

    #[test]
    fn tokens_outlive_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let first = pairing(&dir);
        let token = first.pair(&first.code(), None).unwrap().unwrap();

        let saved = std::fs::read_to_string(&first.file).unwrap();
        assert!(!saved.contains(&token), "only the hash is stored");
        assert_eq!(std::fs::metadata(&first.file).unwrap().permissions().mode() & 0o777, 0o600);
        assert!(pairing(&dir).verify(&token));

        // The next pairing would write a new file without the tokens in this one.
        std::fs::write(&first.file, "{").unwrap();
        let error = Pairing::load(first.file).err().unwrap();
        assert!(format!("{error:#}").contains("hive-tokens.json. Repair or delete it"), "{error:#}");
    }

    #[test]
    fn what_can_not_be_saved_did_not_happen_and_can_be_tried_again() {
        let dir = tempfile::tempdir().unwrap();
        let pairing = pairing(&dir);
        let token = pairing.pair(&pairing.code(), None).unwrap().unwrap();
        let blocked = pairing.file.with_added_extension("tmp");
        std::fs::create_dir(&blocked).unwrap();

        let code = pairing.code();
        assert!(pairing.pair(&code, None).is_err());
        assert!(pairing.revoke(&token).is_err());
        assert!(pairing.verify(&token));
        assert_eq!((pairing.code(), pairing.tokens.read().unwrap().len()), (code.clone(), 1));

        std::fs::remove_dir(&blocked).unwrap();
        assert!(pairing.revoke(&token).unwrap());
        assert!(pairing.pair(&code, None).unwrap().is_some());
    }
}
