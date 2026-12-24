//! Pairing: how a website gets a token for this hive
//!
//! The hive prints a one-time code. `POST /v1/pair` trades it for a token, which the website sends with every request
//! from then on. `DELETE /v1/pair` revokes the token it is sent with.

use axum::{
    extract::State,
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use rand::Rng;
use rbee_daemon::Access;
use rbee_jobs::{bearer, same_secret};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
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
        let mut rng = rand::rngs::OsRng;
        let letter = |_| CODE_ALPHABET[rng.gen_range(0..CODE_ALPHABET.len())] as char;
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
    hive_id: String,
    code: Mutex<PairingCode>,
    tokens: RwLock<Vec<StoredToken>>,
    file: PathBuf,
}

impl Pairing {
    /// A new code, and the tokens stored in `file`
    pub(crate) fn load(hive_id: String, file: PathBuf) -> Self {
        let tokens = read_token_file(&file).unwrap_or_else(|error| {
            tracing::warn!("Browsers must pair again, {} can not be read: {error}", file.display());
            Vec::new()
        });
        Self { hive_id, code: Mutex::new(PairingCode::new()), tokens: RwLock::new(tokens), file }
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

    /// The token for a valid code. The code is replaced after that, and after too many wrong ones.
    fn pair(&self, code: &str, origin: Option<String>) -> Option<String> {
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
            return None;
        }
        *current = PairingCode::new();
        drop(current);

        let mut bytes = [0u8; 32];
        rand::rngs::OsRng.fill(&mut bytes);
        let token = format!("rbee_{}", hex(&bytes));
        let created_at = chrono::Utc::now().to_rfc3339();
        let mut tokens = self.tokens.write().expect("token lock");
        tokens.push(StoredToken { sha256: sha256_hex(&token), origin, created_at });
        self.save(&tokens);
        drop(tokens);
        tracing::info!("A browser was paired");
        self.announce_code();
        Some(token)
    }

    /// Whether this hive gave out `token` and did not revoke it
    pub(crate) fn verify(&self, token: &str) -> bool {
        let hash = sha256_hex(token);
        self.tokens.read().expect("token lock").iter().any(|stored| stored.sha256 == hash)
    }

    /// Whether `token` was one to revoke
    fn revoke(&self, token: &str) -> bool {
        let hash = sha256_hex(token);
        let mut tokens = self.tokens.write().expect("token lock");
        let before = tokens.len();
        tokens.retain(|stored| stored.sha256 != hash);
        let removed = tokens.len() != before;
        if removed {
            self.save(&tokens);
        }
        removed
    }

    fn save(&self, tokens: &[StoredToken]) {
        if let Err(error) = write_token_file(&self.file, tokens) {
            tracing::warn!("Could not save the paired tokens to {}: {error}", self.file.display());
        }
    }
}

fn read_token_file(path: &Path) -> std::io::Result<Vec<StoredToken>> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(serde_json::from_str::<TokenFile>(&text)?.tokens),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(Vec::new()),
        Err(error) => Err(error),
    }
}

fn write_token_file(path: &Path, tokens: &[StoredToken]) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;

    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let json = serde_json::to_string_pretty(&TokenFile { tokens: tokens.to_vec() })?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, json)?;
    std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))?;
    std::fs::rename(tmp, path)
}

/// `/v1/pair`, which is outside the access rule, and `/v1/pair/code`
pub(crate) fn routes(pairing: Arc<Pairing>, access: Access) -> Router {
    Router::new()
        .route("/v1/pair", post(pair).delete(unpair))
        .route("/v1/pair/code", get(code))
        .with_state((pairing, access))
}

type PairState = State<(Arc<Pairing>, Access)>;

#[derive(Deserialize)]
struct PairRequest {
    /// Case, dashes and spaces do not matter.
    code: String,
}

async fn pair(
    State((pairing, access)): PairState,
    headers: HeaderMap,
    Json(PairRequest { code }): Json<PairRequest>,
) -> Result<Response, Response> {
    access.check_origin(&headers)?;
    let origin = headers.get(header::ORIGIN).and_then(|origin| origin.to_str().ok()).map(str::to_string);
    let token = pairing.pair(&code, origin).ok_or_else(|| {
        let message = "That pairing code is wrong or was already used. Check the code the hive printed.";
        unauthorized("invalid_code", message)
    })?;
    Ok(Json(json!({"token": token, "token_type": "Bearer", "hive_id": pairing.hive_id})).into_response())
}

async fn unpair(State((pairing, access)): PairState, headers: HeaderMap) -> Result<StatusCode, Response> {
    access.check_origin(&headers)?;
    match bearer(&headers) {
        Some(token) if pairing.revoke(token) => Ok(StatusCode::NO_CONTENT),
        _ => Err(unauthorized("invalid_token", "No valid pairing token was sent.")),
    }
}

async fn code(State((pairing, access)): PairState, headers: HeaderMap) -> Result<Response, Response> {
    access.refuse_websites(&headers)?;
    let paired_tokens = pairing.tokens.read().expect("token lock").len();
    Ok(Json(json!({"code": pairing.code(), "paired_tokens": paired_tokens})).into_response())
}

fn unauthorized(error: &str, message: &str) -> Response {
    (StatusCode::UNAUTHORIZED, Json(json!({"error": error, "message": message}))).into_response()
}

fn sha256_hex(text: &str) -> String {
    hex(&Sha256::digest(text.as_bytes()))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pairing(dir: &tempfile::TempDir) -> Pairing {
        Pairing::load("localhost".into(), dir.path().join("rbee/hive-tokens.json"))
    }

    #[test]
    fn pairing_gives_a_token_and_replaces_the_code() {
        let dir = tempfile::tempdir().unwrap();
        let pairing = pairing(&dir);
        let code = pairing.code();
        assert_eq!(code.len(), CODE_LEN + 1);

        let token = pairing.pair(&code.to_lowercase(), None).unwrap();
        assert!(token.starts_with("rbee_"));
        assert!(pairing.verify(&token));
        assert!(!pairing.verify("rbee_nope"));

        assert_ne!(pairing.code(), code);
        assert_eq!(pairing.pair(&code, None), None);

        assert!(pairing.revoke(&token));
        assert!(!pairing.verify(&token));
    }

    #[test]
    fn too_many_wrong_codes_replace_the_code() {
        let dir = tempfile::tempdir().unwrap();
        let pairing = pairing(&dir);
        let code = pairing.code();
        for _ in 0..MAX_FAILED_ATTEMPTS {
            assert_eq!(pairing.code(), code);
            assert_eq!(pairing.pair("AAAA-AAAA", None), None);
        }
        assert_ne!(pairing.code(), code);
    }

    #[test]
    fn tokens_outlive_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let first = pairing(&dir);
        let token = first.pair(&first.code(), None).unwrap();

        let saved = std::fs::read_to_string(&first.file).unwrap();
        assert!(!saved.contains(&token), "only the hash is stored");
        assert!(pairing(&dir).verify(&token));

        std::fs::write(&first.file, "{").unwrap();
        assert!(!pairing(&dir).verify(&token));
    }
}
