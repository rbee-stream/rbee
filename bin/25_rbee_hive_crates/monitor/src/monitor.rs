//! Process monitoring with cgroup support
//!
//! Architecture:
//! - Linux: Use cgroup v2 for resource limits and monitoring
//! - macOS/Windows: Plain process spawn (no cgroups)
//!
//! cgroup structure:
//! /sys/fs/cgroup/rbee.slice/{group}/{instance}/
//!
//! Example:
//! /sys/fs/cgroup/rbee.slice/llm/8080/

use crate::MonitorConfig;
use rbee_contract::ProcessStats;
use anyhow::{Context, Result};
use std::process::Stdio;
use tokio::process::Child;

/// Process monitor for spawning and monitoring processes
pub struct ProcessMonitor;

impl ProcessMonitor {
    /// Spawn a monitored process
    ///
    /// # Linux
    /// - Creates cgroup at /sys/fs/cgroup/rbee.slice/{group}/{instance}/
    /// - Spawns process in cgroup
    /// - Applies CPU/memory limits if specified
    ///
    /// # macOS/Windows
    /// - Plain nohup spawn (no cgroups)
    /// - Limits are ignored (not supported)
    ///
    /// # Arguments
    /// - `config`: Monitoring configuration (group, instance, limits)
    /// - `binary_path`: Path to binary to execute
    /// - `args`: Command-line arguments
    ///
    /// # Returns
    /// The spawned process. It goes on when this is dropped.
    pub async fn spawn_monitored(
        config: MonitorConfig,
        binary_path: &str,
        args: Vec<String>,
    ) -> Result<Child> {
        #[cfg(target_os = "linux")]
        {
            Self::spawn_linux_cgroup(config, binary_path, args).await
        }

        #[cfg(not(target_os = "linux"))]
        {
            Self::spawn_fallback(config, binary_path, args).await
        }
    }

    /// Collect statistics for a specific process group/instance
    ///
    /// # Linux
    /// Reads from cgroup files:
    /// - cgroup.procs (PIDs)
    /// - cpu.stat (CPU usage)
    /// - memory.current (RSS)
    /// - io.stat (I/O rates)
    ///
    /// # macOS/Windows
    /// Uses ps/tasklist (best-effort)
    pub async fn collect_stats(group: &str, instance: &str) -> Result<ProcessStats> {
        #[cfg(target_os = "linux")]
        {
            Self::collect_stats_linux(group, instance).await
        }

        #[cfg(not(target_os = "linux"))]
        {
            Self::collect_stats_fallback(group, instance).await
        }
    }

    /// Enumerate all monitored processes
    ///
    /// # Linux
    /// Walks /sys/fs/cgroup/rbee.slice/ tree
    ///
    /// # macOS/Windows
    /// Returns empty list (not implemented)
    pub async fn enumerate_all() -> Result<Vec<ProcessStats>> {
        #[cfg(target_os = "linux")]
        {
            Self::enumerate_all_linux().await
        }

        #[cfg(not(target_os = "linux"))]
        {
            Ok(Vec::new())
        }
    }

    // ========================================================================
    // LINUX IMPLEMENTATION (cgroup v2)
    // ========================================================================

    #[cfg(target_os = "linux")]
    async fn spawn_linux_cgroup(
        config: MonitorConfig,
        binary_path: &str,
        args: Vec<String>,
    ) -> Result<Child> {
        use std::fs;
        use std::io::Write;
        use tokio::process::Command;

        // Step 1: Create cgroup directory
        let cgroup_path = format!("/sys/fs/cgroup/rbee.slice/{}/{}", config.group, config.instance);

        // /sys/fs/cgroup/rbee.slice needs root (or a delegated cgroup). Without it, start
        // the process unmonitored instead of refusing to start it at all.
        if let Err(e) = fs::create_dir_all(&cgroup_path) {
            tracing::warn!(
                "Cannot create cgroup {} ({}); starting {} without resource monitoring",
                cgroup_path,
                e,
                binary_path
            );
            eprintln!(
                "⚠️  Cannot create cgroup {} ({}); starting without resource monitoring",
                cgroup_path, e
            );
            return Self::spawn_fallback(config, binary_path, args).await;
        }

        // Step 2: Apply resource limits (if specified)
        if let Some(cpu_limit) = &config.cpu_limit {
            // cpu.max format: "quota period" (e.g., "200000 100000" = 200% = 2 cores)
            // Parse "200%" → 200000 quota, 100000 period
            let quota = if cpu_limit.ends_with('%') {
                let pct: u64 = cpu_limit.trim_end_matches('%').parse()
                    .context("Invalid CPU limit format")?;
                pct * 1000 // 100% = 100000 quota
            } else {
                return Err(anyhow::anyhow!("CPU limit must be in format '200%'"));
            };
            
            let cpu_max = format!("{} 100000", quota);
            fs::write(format!("{}/cpu.max", cgroup_path), cpu_max)
                .context("Failed to set CPU limit")?;
        }

        if let Some(memory_limit) = &config.memory_limit {
            // memory.max format: bytes (e.g., "4294967296" = 4GB)
            // Parse "4G" → 4294967296
            let bytes = Self::parse_memory_limit(memory_limit)?;
            fs::write(format!("{}/memory.max", cgroup_path), bytes.to_string())
                .context("Failed to set memory limit")?;
        }

        // Step 3: Spawn process
        let mut cmd = Command::new(binary_path);
        cmd.args(&args).envs(config.env.iter().cloned());
        let (stdout, stderr) = Self::log_stdio(&config);
        cmd.stdout(stdout);
        cmd.stderr(stderr);
        cmd.stdin(Stdio::null());

        let child = cmd.spawn().context("Failed to spawn process")?;
        let pid = child.id().context("Failed to get PID")?;

        // Step 4: Move process to cgroup. The process is already running, so a failure
        // here only loses monitoring; it must not report the start as failed.
        let moved = fs::OpenOptions::new()
            .append(true)
            .open(format!("{}/cgroup.procs", cgroup_path))
            .and_then(|mut procs_file| writeln!(procs_file, "{}", pid));
        if let Err(e) = moved {
            tracing::warn!("Started PID {} but could not move it into {}: {}", pid, cgroup_path, e);
        }

        Ok(child)
    }

    #[cfg(target_os = "linux")]
    async fn collect_stats_linux(group: &str, instance: &str) -> Result<ProcessStats> {
        use std::fs;

        let cgroup_path = format!("/sys/fs/cgroup/rbee.slice/{}/{}", group, instance);

        // Read PIDs
        let procs = fs::read_to_string(format!("{}/cgroup.procs", cgroup_path))
            .context("Failed to read cgroup.procs")?;
        let pid: u32 = procs.lines().next()
            .context("No processes in cgroup")?
            .parse()
            .context("Invalid PID")?;

        // Read CPU stats
        let cpu_stat = fs::read_to_string(format!("{}/cpu.stat", cgroup_path))
            .context("Failed to read cpu.stat")?;
        let cpu_pct = Self::parse_cpu_stat(&cpu_stat)?;

        // Read memory stats
        let memory_current = fs::read_to_string(format!("{}/memory.current", cgroup_path))
            .context("Failed to read memory.current")?;
        let rss_bytes: u64 = memory_current.trim().parse()
            .context("Invalid memory.current")?;
        let rss_mb = rss_bytes / 1024 / 1024;

        // Read I/O stats
        let io_stat = fs::read_to_string(format!("{}/io.stat", cgroup_path))
            .unwrap_or_default();
        let (io_r_mb_s, io_w_mb_s) = Self::parse_io_stat(&io_stat)?;

        // Calculate uptime (simplified - use process start time)
        let uptime_s = Self::get_process_uptime(pid)?;
        
        // Query GPU stats
        let (gpu_util_pct, vram_mb) = Self::query_nvidia_smi(pid).unwrap_or((0.0, 0));
        
        // Query total GPU VRAM (Critical Issue #5)
        let total_vram_mb = Self::query_total_gpu_vram().unwrap_or(24576); // Default 24GB
        
        // Extract model from command line
        let model = Self::extract_model_from_cmdline(pid).unwrap_or(None);

        Ok(ProcessStats {
            pid,
            group: group.to_string(),
            instance: instance.to_string(),
            cpu_pct,
            rss_mb,
            io_r_mb_s,
            io_w_mb_s,
            uptime_s,
            gpu_util_pct, // GPU utilization
            vram_mb, // GPU memory used
            total_vram_mb, // Total GPU memory available
            model, // Model name
        })
    }

    #[cfg(target_os = "linux")]
    async fn enumerate_all_linux() -> Result<Vec<ProcessStats>> {
        use std::fs;

        let base_path = "/sys/fs/cgroup/rbee.slice";
        let mut stats = Vec::new();

        // Walk rbee.slice/{group}/{instance}; a missing slice just means no cgrouped
        // workers. Continue on errors so one bad worker doesn't hide the rest.
        let group_entries: Vec<_> = fs::read_dir(base_path).map(|d| d.collect()).unwrap_or_default();
        for group_entry in group_entries {
            let group_entry = match group_entry {
                Ok(e) => e,
                Err(e) => {
                    tracing::warn!("Failed to read group entry: {}", e);
                    continue;
                }
            };
            let group_name = group_entry.file_name().to_string_lossy().to_string();

            if !group_entry.path().is_dir() {
                continue;
            }

            let instances = match fs::read_dir(group_entry.path()) {
                Ok(i) => i,
                Err(e) => {
                    tracing::warn!("Failed to read instances for group {}: {}", group_name, e);
                    continue;
                }
            };

            for instance_entry in instances {
                let instance_entry = match instance_entry {
                    Ok(e) => e,
                    Err(e) => {
                        tracing::warn!("Failed to read instance entry in group {}: {}", group_name, e);
                        continue;
                    }
                };
                let instance_name = instance_entry.file_name().to_string_lossy().to_string();

                if !instance_entry.path().is_dir() {
                    continue;
                }

                // Collect stats for this instance, continue on error (Critical Issue #7)
                match Self::collect_stats_linux(&group_name, &instance_name).await {
                    Ok(stat) => stats.push(stat),
                    Err(e) => {
                        tracing::warn!("Failed to collect stats for {}/{}: {}", group_name, instance_name, e);
                        // Continue collecting other workers
                    }
                }
            }
        }

        // Workers started without a cgroup (the hive is not root, or cgroups are
        // unavailable) are found by their command line instead.
        let known: std::collections::HashSet<u32> = stats.iter().map(|s| s.pid).collect();
        for (pid, group, instance) in Self::find_uncgrouped_workers() {
            if !known.contains(&pid) {
                stats.push(Self::collect_stats_for_pid(pid, &group, &instance));
            }
        }

        Ok(stats)
    }

    /// Worker processes of this user, found via /proc: `(pid, group, port)`.
    ///
    /// A worker is a process whose executable name contains "worker-rbee" and that
    /// has a `--port` argument. LLM workers go in group "llm", image workers in "sd".
    #[cfg(target_os = "linux")]
    fn find_uncgrouped_workers() -> Vec<(u32, String, String)> {
        use std::os::unix::fs::MetadataExt;
        let my_uid = match std::fs::metadata("/proc/self") {
            Ok(m) => m.uid(),
            Err(_) => return Vec::new(),
        };
        let Ok(entries) = std::fs::read_dir("/proc") else { return Vec::new() };
        let mut found = Vec::new();
        for entry in entries.flatten() {
            let Some(pid) = entry.file_name().to_str().and_then(|n| n.parse::<u32>().ok()) else { continue };
            if entry.metadata().map(|m| m.uid()).ok() != Some(my_uid) {
                continue;
            }
            let Ok(cmdline) = std::fs::read(format!("/proc/{pid}/cmdline")) else { continue };
            let args: Vec<String> = cmdline
                .split(|b| *b == 0)
                .filter(|a| !a.is_empty())
                .map(|a| String::from_utf8_lossy(a).into_owned())
                .collect();
            if let Some((group, port)) = worker_identity(&args) {
                found.push((pid, group, port));
            }
        }
        found
    }

    /// Stats for a worker that is not in a cgroup (CPU and IO are not measured)
    #[cfg(target_os = "linux")]
    fn collect_stats_for_pid(pid: u32, group: &str, instance: &str) -> ProcessStats {
        let rss_mb = std::fs::read_to_string(format!("/proc/{pid}/status"))
            .ok()
            .and_then(|status| {
                status
                    .lines()
                    .find(|l| l.starts_with("VmRSS:"))
                    .and_then(|l| l.split_whitespace().nth(1))
                    .and_then(|kb| kb.parse::<u64>().ok())
            })
            .map_or(0, |kb| kb / 1024);
        let (gpu_util_pct, vram_mb) = Self::query_nvidia_smi(pid).unwrap_or((0.0, 0));
        ProcessStats {
            pid,
            group: group.to_string(),
            instance: instance.to_string(),
            cpu_pct: 0.0,
            rss_mb,
            io_r_mb_s: 0.0,
            io_w_mb_s: 0.0,
            uptime_s: Self::get_process_uptime(pid).unwrap_or(0),
            gpu_util_pct,
            vram_mb,
            total_vram_mb: Self::query_total_gpu_vram().unwrap_or(0),
            model: Self::extract_model_from_cmdline(pid).unwrap_or(None),
        }
    }

    /// stdout/stderr for a spawned process: `$RBEE_LOG_DIR` or `~/.cache/rbee/logs`,
    /// file `{group}-{instance}.log`. Falls back to discarding output.
    fn log_stdio(config: &MonitorConfig) -> (Stdio, Stdio) {
        let dir = std::env::var_os("RBEE_LOG_DIR")
            .map(std::path::PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| std::path::Path::new(&h).join(".cache/rbee/logs")));
        let file = dir.and_then(|dir| {
            std::fs::create_dir_all(&dir).ok()?;
            std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(dir.join(format!("{}-{}.log", config.group, config.instance)))
                .ok()
        });
        match file.and_then(|f| f.try_clone().ok().map(|f2| (f, f2))) {
            Some((out, err)) => (Stdio::from(out), Stdio::from(err)),
            None => (Stdio::null(), Stdio::null()),
        }
    }

    // ========================================================================
    // FALLBACK IMPLEMENTATION (macOS/Windows)
    // ========================================================================

    /// Plain spawn without cgroups (macOS/Windows, or Linux without cgroup access)
    async fn spawn_fallback(
        config: MonitorConfig,
        binary_path: &str,
        args: Vec<String>,
    ) -> Result<Child> {
        use tokio::process::Command;

        // Plain nohup spawn (no cgroups on macOS/Windows)
        let mut cmd = Command::new(binary_path);
        cmd.args(&args).envs(config.env.iter().cloned());
        let (stdout, stderr) = Self::log_stdio(&config);
        cmd.stdout(stdout);
        cmd.stderr(stderr);
        cmd.stdin(Stdio::null());

        cmd.spawn().context("Failed to spawn process")
    }

    #[cfg(not(target_os = "linux"))]
    async fn collect_stats_fallback(_group: &str, _instance: &str) -> Result<ProcessStats> {
        // Not implemented on macOS/Windows
        anyhow::bail!("Process monitoring not supported on this platform")
    }
    
    // Fallback stubs for non-Linux platforms
    #[cfg(not(target_os = "linux"))]
    fn query_nvidia_smi(_pid: u32) -> Result<(f64, u64)> {
        Ok((0.0, 0))
    }
    
    #[cfg(not(target_os = "linux"))]
    fn extract_model_from_cmdline(_pid: u32) -> Result<Option<String>> {
        Ok(None)
    }

    // ========================================================================
    // HELPER FUNCTIONS
    // ========================================================================

    #[cfg(target_os = "linux")]
    fn parse_memory_limit(limit: &str) -> Result<u64> {
        let limit = limit.to_uppercase();
        
        if let Some(val) = limit.strip_suffix('G') {
            let gb: u64 = val.parse().context("Invalid memory limit")?;
            Ok(gb * 1024 * 1024 * 1024)
        } else if let Some(val) = limit.strip_suffix('M') {
            let mb: u64 = val.parse().context("Invalid memory limit")?;
            Ok(mb * 1024 * 1024)
        } else {
            limit.parse().context("Invalid memory limit format")
        }
    }

    #[cfg(target_os = "linux")]
    fn parse_cpu_stat(stat: &str) -> Result<f64> {
        // CPU% calculation from cgroup cpu.stat (Critical Issue #2)
        // Note: This is a simplified implementation that returns cumulative usage
        // A proper implementation would track deltas over time, but that requires
        // maintaining state between calls. For now, we return 0.0 as a safe default.
        // The actual CPU usage can be monitored via other tools if needed.
        
        // cpu.stat format:
        // usage_usec 12345678
        // user_usec 1234567
        // system_usec 123456
        
        for line in stat.lines() {
            if line.starts_with("usage_usec") {
                let parts: Vec<&str> = line.split_whitespace().collect();
                if parts.len() >= 2 {
                    let _usage_usec: u64 = parts[1].parse().unwrap_or(0);
                    // TODO: Implement delta tracking for accurate CPU%
                    // For now, return 0.0 (safe default)
                    return Ok(0.0);
                }
            }
        }
        
        Ok(0.0)
    }

    #[cfg(target_os = "linux")]
    fn parse_io_stat(_stat: &str) -> Result<(f64, f64)> {
        // I/O rate calculation from cgroup io.stat (Critical Issue #3)
        // Note: This requires tracking deltas over time to calculate rates
        // A proper implementation would maintain state between calls
        // For now, we return 0.0 as a safe default (I/O metrics not used for scheduling)
        
        // io.stat format:
        // 8:0 rbytes=1234567 wbytes=7654321 rios=100 wios=200
        
        // TODO: Implement delta tracking for accurate I/O rates
        // For now, return 0.0 (safe default, low priority)
        Ok((0.0, 0.0))
    }

    // Query nvidia-smi for GPU stats
    #[cfg(target_os = "linux")]
    fn query_nvidia_smi(pid: u32) -> Result<(f64, u64)> {
        use std::process::Command;
        
        
        // Per-process GPU utilisation is not available from --query-compute-apps
        // (asking for it makes nvidia-smi fail), so only VRAM is reported.
        let output = std::thread::spawn(move || {
            Command::new("nvidia-smi")
                .args(&[
                    "--query-compute-apps=pid,used_memory",
                    "--format=csv,noheader,nounits"
                ])
                .output()
        })
        .join()
        .ok()
        .and_then(|r| r.ok());
        
        // If nvidia-smi not available or fails, return zeros (graceful degradation)
        let output = match output {
            Some(o) => o,
            None => return Ok((0.0, 0)),
        };
        
        if !output.status.success() {
            return Ok((0.0, 0));
        }
        
        let stdout = String::from_utf8_lossy(&output.stdout);
        for line in stdout.lines() {
            let parts: Vec<&str> = line.split(',').map(|s| s.trim()).collect();
            if parts.len() >= 2 {
                if let Ok(proc_pid) = parts[0].parse::<u32>() {
                    if proc_pid == pid {
                        let vram_mb: u64 = parts[1].parse().unwrap_or(0);
                        return Ok((0.0, vram_mb));
                    }
                }
            }
        }
        
        // Process not using GPU
        Ok((0.0, 0))
    }
    
    // Query total GPU VRAM (Critical Issue #5)
    #[cfg(target_os = "linux")]
    fn query_total_gpu_vram() -> Result<u64> {
        use std::process::Command;
        
        // Query: nvidia-smi --query-gpu=memory.total --format=csv,noheader,nounits
        // Returns total VRAM in MB for first GPU
        let output = std::thread::spawn(move || {
            Command::new("nvidia-smi")
                .args(&[
                    "--query-gpu=memory.total",
                    "--format=csv,noheader,nounits"
                ])
                .output()
        })
        .join()
        .ok()
        .and_then(|r| r.ok());
        
        // If nvidia-smi not available or fails, return default 24GB
        let output = match output {
            Some(o) => o,
            None => return Ok(24576),
        };
        
        if !output.status.success() {
            return Ok(24576);
        }
        
        let stdout = String::from_utf8_lossy(&output.stdout);
        let vram_mb = stdout.trim().parse().unwrap_or(24576);
        Ok(vram_mb)
    }
    
    // Extract model name from command line
    #[cfg(target_os = "linux")]
    fn extract_model_from_cmdline(pid: u32) -> Result<Option<String>> {
        use std::fs;
        
        let cmdline_path = format!("/proc/{}/cmdline", pid);
        let cmdline = match fs::read_to_string(&cmdline_path) {
            Ok(c) => c,
            Err(_) => return Ok(None),
        };
        
        // cmdline is null-separated: "llm-worker-rbee\0--model\0llama-3.2-1b\0--port\08080"
        let args: Vec<&str> = cmdline.split('\0').filter(|s| !s.is_empty()).collect();
        
        Ok(model_from_args(&args))
    }

    #[cfg(target_os = "linux")]
    fn get_process_uptime(pid: u32) -> Result<u64> {
        use std::fs;
        
        // Read /proc/{pid}/stat
        let stat = fs::read_to_string(format!("/proc/{}/stat", pid))
            .context("Failed to read /proc/pid/stat")?;
        
        // Field 22 is starttime (jiffies since boot)
        let fields: Vec<&str> = stat.split_whitespace().collect();
        if fields.len() < 22 {
            return Ok(0);
        }
        
        let starttime: u64 = fields[21].parse().unwrap_or(0);
        
        // Read system uptime
        let uptime_str = fs::read_to_string("/proc/uptime")
            .context("Failed to read /proc/uptime")?;
        let system_uptime: f64 = uptime_str.split_whitespace()
            .next()
            .unwrap_or("0")
            .parse()
            .unwrap_or(0.0);
        
        // Calculate process uptime (simplified)
        let hz = 100; // Assume 100 Hz (typical)
        let process_start_secs = starttime / hz;
        let uptime_s = system_uptime as u64 - process_start_secs;
        
        Ok(uptime_s)
    }
}

/// `(group, port)` if `args` is the command line of an rbee worker
fn worker_identity(args: &[String]) -> Option<(String, String)> {
    let exe = std::path::Path::new(args.first()?).file_name()?.to_str()?;
    if !exe.contains("worker-rbee") {
        return None;
    }
    let port = args.windows(2).find(|w| w[0] == "--port").map(|w| w[1].clone())?;
    let group = if exe.starts_with("sd-") { "sd" } else { "llm" };
    Some((group.to_string(), port))
}

/// Model a worker serves: its `--model-ref` id (without the "hf:" prefix) if given,
/// otherwise its `--model` path. The queen matches requests against this.
fn model_from_args<S: AsRef<str>>(args: &[S]) -> Option<String> {
    let value = |flag: &str| {
        args.windows(2).find(|w| w[0].as_ref() == flag).map(|w| w[1].as_ref().to_string())
    };
    value("--model-ref")
        .map(|r| r.strip_prefix("hf:").unwrap_or(&r).to_string())
        .or_else(|| value("--model"))
}

#[cfg(test)]
mod cmdline_tests {
    use super::*;

    fn args(s: &str) -> Vec<String> {
        s.split(' ').map(String::from).collect()
    }

    #[test]
    fn identifies_workers_by_executable_and_port() {
        let w = args("/home/u/.local/bin/llm-worker-rbee-cuda --worker-id w --model /m.gguf --port 8081");
        assert_eq!(worker_identity(&w), Some(("llm".into(), "8081".into())));
        let sd = args("sd-worker-rbee-cpu --port 8090");
        assert_eq!(worker_identity(&sd), Some(("sd".into(), "8090".into())));
        assert_eq!(worker_identity(&args("llm-worker-rbee-cpu --model x")), None);
        assert_eq!(worker_identity(&args("python server.py --port 8081")), None);
    }

    #[test]
    fn model_prefers_model_ref() {
        assert_eq!(model_from_args(&args("w --model /m.gguf --model-ref hf:Qwen/X")).as_deref(), Some("Qwen/X"));
        assert_eq!(model_from_args(&args("w --model /m.gguf")).as_deref(), Some("/m.gguf"));
        assert_eq!(model_from_args(&args("w --port 1")), None);
    }
}
