use crate::{InferRequest, PROTOCOL};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "operation", rename_all = "snake_case")]
pub enum WorkerRequest {
    Infer(InferRequest),
}

/// Exit code of a worker whose port was taken before it could listen. Its hive tries another one.
pub const EXIT_PORT_TAKEN: i32 = 98;

/// How long a worker that is told to stop lets its running answer go on
pub const LAST_ANSWER: Duration = Duration::from_secs(10);

/// What a worker prints after its name for `--version`. Its hive starts only one of its own version and protocol.
pub fn worker_version(version: &str) -> String {
    format!("{version} (protocol {PROTOCOL})")
}

/// Answer to a worker's `GET /health`: with status 503 while it loads its model, and 200 after.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum WorkerHealth {
    Loading {
        /// Time since the work last got a step further
        idle_ms: u64,
    },
    Ready {
        /// It generates an answer
        busy: bool,
        /// Time since the work last got a step further
        idle_ms: u64,
        /// Id of the model it serves
        model: String,
    },
}

/// What a worker does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum WorkerKind {
    Llm,
}

impl WorkerKind {
    pub const ALL: [Self; 1] = [Self::Llm];

    const fn name(self) -> &'static str {
        match self {
            Self::Llm => "llm-worker-rbee",
        }
    }

    /// File name of its program for `backend`
    pub fn program(self, backend: Backend) -> String {
        format!("{}-{backend}", self.name())
    }
}

/// What a worker computes on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum Backend {
    Cpu,
    Cuda,
    Metal,
    Rocm,
}

impl Backend {
    pub const ALL: [Self; 4] = [Self::Cpu, Self::Cuda, Self::Metal, Self::Rocm];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Cpu => "cpu",
            Self::Cuda => "cuda",
            Self::Metal => "metal",
            Self::Rocm => "rocm",
        }
    }
}

impl fmt::Display for Backend {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnknownBackend(String);

impl fmt::Display for UnknownBackend {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "unknown backend '{}', expected one of: {}", self.0, Backend::ALL.map(Backend::as_str).join(", "))
    }
}

impl std::error::Error for UnknownBackend {}

impl FromStr for Backend {
    type Err = UnknownBackend;

    fn from_str(s: &str) -> Result<Self, UnknownBackend> {
        Self::ALL.into_iter().find(|b| b.as_str() == s).ok_or_else(|| UnknownBackend(s.to_string()))
    }
}

/// A worker program of a release. `os` and `arch` are named as in `std::env::consts`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "ts", derive(specta::Type))]
pub struct Build {
    pub os: &'static str,
    pub arch: &'static str,
    pub kind: WorkerKind,
    pub backend: Backend,
    /// Lowest CUDA compute capability it runs on
    pub min_compute: Option<(u8, u8)>,
    /// It is built for x86-64-v3, so the processor needs AVX2 and FMA
    pub avx2: bool,
}

impl Build {
    /// File name of the archive in a release that holds its program
    pub fn archive(&self) -> String {
        format!("{}-{}-{}-{}.tar.gz", self.kind.name(), self.os, self.arch, self.backend)
    }
}

const fn llm(os: &'static str, arch: &'static str, backend: Backend) -> Build {
    Build { os, arch, kind: WorkerKind::Llm, backend, min_compute: None, avx2: false }
}

/// What .github/workflows/release.yml builds, see tests/release.rs.
pub const RELEASED_BUILDS: &[Build] = &[
    Build { avx2: true, ..llm("linux", "x86_64", Backend::Cpu) },
    Build { min_compute: Some((8, 0)), ..llm("linux", "x86_64", Backend::Cuda) },
    llm("linux", "aarch64", Backend::Cpu),
    llm("macos", "aarch64", Backend::Metal),
    Build { avx2: true, ..llm("macos", "x86_64", Backend::Cpu) },
];

/// `general.architecture` of the GGUF files the text worker loads.
pub const SUPPORTED_ARCHITECTURES: &[&str] = &["llama", "qwen2", "phi3", "gemma3"];

/// Types of the tensors in the GGUF files the text worker loads, with their numbers in a file. Candle reads no others.
pub const SUPPORTED_TENSOR_TYPES: &[(u32, &str)] = &[
    (0, "F32"),
    (1, "F16"),
    (2, "Q4_0"),
    (3, "Q4_1"),
    (6, "Q5_0"),
    (7, "Q5_1"),
    (8, "Q8_0"),
    (9, "Q8_1"),
    (10, "Q2_K"),
    (11, "Q3_K"),
    (12, "Q4_K"),
    (13, "Q5_K"),
    (14, "Q6_K"),
    (15, "Q8_K"),
    (30, "BF16"),
];

/// `<architecture>.rope.scaling.type` of the GGUF files the text worker loads. Most files have none.
pub const SUPPORTED_ROPE_SCALING: &[&str] = &["none", "linear", "longrope"];

/// `tokenizer.ggml.model` of the GGUF files the text worker loads.
pub const SUPPORTED_TOKENIZERS: &[&str] = &["llama", "gpt2"];

/// `tokenizer.ggml.pre` of the GGUF files the text worker loads, for a file whose `tokenizer.ggml.model` is `gpt2`.
/// It says how a text is split before it becomes tokens.
pub const SUPPORTED_PRETOKENIZERS: &[&str] = &[
    "gpt-2",
    "llama-bpe",
    "llama3",
    "llama-v3",
    "smaug-bpe",
    "dbrx",
    "qwen2",
    "deepseek-r1-qwen",
    "tekken",
    "smollm",
];
