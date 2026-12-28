//! Finding and running the command-line apps that use the person's own plan. Each question
//! runs in an empty scratch folder with no tools but the coach's own, so text in a game file
//! can't get a model to read other files or run commands.

use std::path::{Path, PathBuf};
use std::process::{Output, Stdio};
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, Command};

use crate::bridge::{self, Bridge};

/// One line of output: a whole answer with its details is far below this.
const MAX_LINE: u64 = 8 << 20;
const MAX_STDERR: u64 = 64 << 10;

/// Finds a command-line app. Apps opened from the Dock, Finder or a desktop menu get a short
/// PATH, so look in the usual install folders too, and as a last resort in the login shell's.
pub async fn find(name: &str) -> Option<PathBuf> {
    let exts: &[&str] = if cfg!(windows) { &[".exe", ".cmd", ""] } else { &[""] };
    let look = |dirs: &[PathBuf]| dirs.iter().flat_map(|d| exts.iter().map(move |e| d.join(format!("{name}{e}")))).find(|p| p.is_file());
    match look(&usual_dirs()) {
        Some(p) => Some(p),
        None => look(login_path().await),
    }
}

/// PATH plus the folders that installers for Claude Code, npm, nvm and Homebrew use.
fn usual_dirs() -> Vec<PathBuf> {
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from);
    // A relative entry would look in whatever folder the app was started from.
    let mut dirs: Vec<PathBuf> =
        std::env::var_os("PATH").map(|p| std::env::split_paths(&p).filter(|d| d.is_absolute()).collect()).unwrap_or_default();
    if let Some(h) = &home {
        for d in [".local/bin", ".claude/local", ".npm-global/bin", ".bun/bin", ".volta/bin", ".cargo/bin"] {
            dirs.push(h.join(d));
        }
        // nvm keeps a folder per Node version; try the newest first.
        if let Ok(entries) = std::fs::read_dir(h.join(".nvm/versions/node")) {
            let version = |p: &PathBuf| -> Vec<u32> {
                let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                name.trim_start_matches('v').split('.').map(|n| n.parse().unwrap_or(0)).collect()
            };
            let mut nvm: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
            nvm.sort_by_key(|p| std::cmp::Reverse(version(p)));
            dirs.extend(nvm.into_iter().map(|p| p.join("bin")));
        }
    }
    if cfg!(unix) {
        dirs.extend(["/usr/local/bin", "/opt/homebrew/bin", "/usr/bin"].map(PathBuf::from));
    }
    if let Some(appdata) = std::env::var_os("APPDATA") {
        dirs.push(PathBuf::from(appdata).join("npm"));
    }
    dirs
}

static LOGIN_PATH: tokio::sync::OnceCell<Vec<PathBuf>> = tokio::sync::OnceCell::const_new();

/// The login shell's PATH, which knows about version managers like asdf, mise or fnm.
/// Asked at most once; not on Windows, where apps already get the full PATH.
async fn login_path() -> &'static [PathBuf] {
    LOGIN_PATH
        .get_or_init(|| async { shell_path().await.map(|p| std::env::split_paths(&p).filter(|d| d.is_absolute()).collect()).unwrap_or_default() })
        .await
}

async fn shell_path() -> Option<String> {
    if cfg!(windows) {
        return None;
    }
    const MARK: &str = "__SIDESTONE_PATH__";
    let shell = std::env::var_os("SHELL")?;
    let fut = Command::new(shell)
        .args(["-ilc", &format!("printf '%s%s%s' {MARK} \"$PATH\" {MARK}")])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .output();
    let out = tokio::time::timeout(Duration::from_secs(5), fut).await.ok()?.ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let (_, rest) = text.split_once(MARK)?;
    let (path, _) = rest.split_once(MARK)?;
    Some(path.to_string())
}

/// The PATH a command-line app runs with: its own folder first, so one installed with npm
/// finds the `node` installed beside it, then the folders `find` looked in.
fn child_path(bin: &Path) -> Option<std::ffi::OsString> {
    let dirs = bin.parent().map(Path::to_path_buf).into_iter().chain(usual_dirs()).chain(LOGIN_PATH.get().into_iter().flatten().cloned());
    std::env::join_paths(dirs).ok()
}

/// Variables that mark a process as running inside Claude Code. If Sidestone was started from
/// there, passing them on would make `claude` refuse to start or skip the person's sign-in.
const NESTED_VARS: &[&str] = &[
    "CLAUDECODE",
    "CLAUDE_CODE_ENTRYPOINT",
    "CLAUDE_CODE_SIMPLE",
    "CLAUDE_CODE_SESSION_ID",
    "CLAUDE_CODE_CHILD_SESSION",
    "CLAUDE_CODE_HOST_SESSION_ID",
    "CLAUDE_CODE_SSE_PORT",
    "CLAUDE_CODE_MESSAGING_SOCKET",
    "CLAUDE_CODE_MESSAGING_TOKEN",
];

/// Keys that would take the place of the person's plan, and be billed. Sidestone says that these
/// apps use the plan. A key for Sidestone goes in its settings.
const KEY_VARS: &[&str] = &["ANTHROPIC_API_KEY", "ANTHROPIC_AUTH_TOKEN", "OPENAI_API_KEY", "CODEX_API_KEY"];

pub fn command(bin: &Path) -> Command {
    let mut cmd = Command::new(bin);
    if let Some(path) = child_path(bin) {
        cmd.env("PATH", path);
    }
    for v in NESTED_VARS.iter().chain(KEY_VARS) {
        cmd.env_remove(v);
    }
    cmd.kill_on_drop(true);
    // Its own group, so that what it starts can be ended with it.
    #[cfg(unix)]
    cmd.process_group(0);
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW: no console flashing up
    cmd
}

pub async fn output(bin: &Path, args: &[&str]) -> Option<Output> {
    let fut = command(bin).args(args).stdin(Stdio::null()).output();
    tokio::time::timeout(Duration::from_secs(15), fut).await.ok()?.ok()
}

/// A running app. Dropping it ends the app and everything it started.
pub struct Running {
    child: Child,
    ended: bool,
}

impl Running {
    pub fn start(cmd: &mut Command) -> Result<Running, String> {
        let child = cmd.spawn().map_err(|e| format!("Could not start the model's app: {e}"))?;
        Ok(Running { child, ended: false })
    }

    /// The pipes: input, output, errors.
    pub fn pipes(&mut self) -> (tokio::process::ChildStdin, BufReader<tokio::process::ChildStdout>, Option<tokio::process::ChildStderr>) {
        let stdin = self.child.stdin.take().expect("piped stdin");
        let stdout = self.child.stdout.take().expect("piped stdout");
        (stdin, BufReader::new(stdout), self.child.stderr.take())
    }

    /// Gives the app a moment to leave by itself.
    async fn leave(&mut self) {
        self.ended = tokio::time::timeout(Duration::from_secs(2), self.child.wait()).await.is_ok_and(|r| r.is_ok());
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        // Once it was waited for, its number may belong to another process.
        let Some(id) = self.child.id().filter(|_| !self.ended) else { return };
        #[cfg(unix)]
        // SAFETY: a plain system call. The child leads this group and was not waited for yet.
        unsafe {
            libc::killpg(id as libc::pid_t, libc::SIGKILL);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            let _ = std::process::Command::new("taskkill")
                .args(["/T", "/F", "/PID", &id.to_string()])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .creation_flags(0x0800_0000)
                .status();
        }
    }
}

/// Runs an app, writes the prompt to its input and hands over each line it prints until
/// `line` says the answer is complete. Returns the end of what it wrote to stderr.
pub async fn run(mut cmd: Command, dir: &Path, prompt: &str, mut line: impl FnMut(&str) -> Result<bool, String>) -> Result<String, String> {
    cmd.current_dir(dir).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut app = Running::start(&mut cmd)?;
    let (mut stdin, mut stdout, stderr) = app.pipes();
    let mut stderr = stderr.expect("piped stderr");
    let write = async {
        let _ = stdin.write_all(prompt.as_bytes()).await;
        drop(stdin);
        // Never finishes first: the output decides when the answer is complete.
        std::future::pending::<()>().await
    };
    let errors = async {
        let mut kept = vec![];
        let _ = (&mut stderr).take(MAX_STDERR).read_to_end(&mut kept).await;
        // Read on, or a chatty app would block on a full pipe.
        let _ = tokio::io::copy(&mut stderr, &mut tokio::io::sink()).await;
        kept
    };
    let read = async {
        while let Some(l) = bridge::read_line(&mut stdout, MAX_LINE).await {
            if line(&String::from_utf8_lossy(&l))? {
                return Ok::<_, String>(true);
            }
        }
        Ok(false)
    };
    tokio::pin!(errors);
    let mut kept = None;
    let done = {
        tokio::pin!(write, read);
        loop {
            tokio::select! {
                r = &mut read => break r?,
                k = &mut errors, if kept.is_none() => kept = Some(k),
                _ = &mut write => {}
            }
        }
    };
    if !done && kept.is_none() {
        kept = tokio::time::timeout(Duration::from_secs(2), errors).await.ok();
    }
    // The answer is ready: nobody has to wait for the app to close.
    tokio::spawn(async move { app.leave().await });
    Ok(String::from_utf8_lossy(&kept.unwrap_or_default()).into_owned())
}

/// How a model's app starts the tool server: this program, with the path of its ticket.
pub struct ToolServer {
    pub command: PathBuf,
    pub args: [String; 2],
    /// What this program needs from the app's environment to start: an AppImage's libraries.
    pub env: Vec<(String, String)>,
}

impl ToolServer {
    pub fn new(bridge: &Bridge, program: Option<&Path>) -> Result<ToolServer, String> {
        let command = match program {
            Some(p) => p.to_path_buf(),
            None => std::env::current_exe().map_err(|e| format!("Could not find Sidestone's own program: {e}"))?,
        };
        let env = std::env::var("LD_LIBRARY_PATH").ok().map(|v| ("LD_LIBRARY_PATH".to_string(), v)).into_iter().collect();
        Ok(ToolServer { command, args: [bridge::FLAG.into(), bridge.ticket.to_string_lossy().into_owned()], env })
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    fn alive(pid: i32) -> bool {
        // A killed process nobody waited for yet still has a number: its state is Z.
        std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|s| !s.contains(") Z"))
    }

    /// A key in the environment would be billed instead of the plan.
    #[test]
    fn keys_in_the_environment_stay_out() {
        let cmd = command(Path::new("/bin/sh"));
        for key in KEY_VARS {
            assert!(cmd.as_std().get_envs().any(|(k, v)| k == *key && v.is_none()), "{key}");
        }
    }

    /// Stopping an answer must also end what the model's app started, such as `node` behind
    /// an npm wrapper or the tool server.
    #[tokio::test]
    async fn dropping_a_run_ends_the_whole_group() {
        let mut cmd = command(Path::new("/bin/sh"));
        cmd.args(["-c", "sleep 300 & echo $!; wait"]);
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let job = tokio::spawn(async move {
            run(cmd, Path::new("/"), "", |l| {
                tx.send(l.trim().parse::<i32>().unwrap()).unwrap();
                Ok(false)
            })
            .await
        });
        let grandchild = rx.recv().await.unwrap();
        assert!(alive(grandchild));
        job.abort();
        let _ = job.await;
        for _ in 0..50 {
            if !alive(grandchild) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("{grandchild} still runs");
    }

    /// More input and errors than a pipe holds, both at once.
    #[tokio::test]
    async fn full_pipes_do_not_block() {
        let mut cmd = command(Path::new("/bin/sh"));
        cmd.args(["-c", "head -c 300000 /dev/zero >&2; wc -c; echo end"]);
        let mut lines = vec![];
        let prompt = "x".repeat(300_000);
        let run = run(cmd, Path::new("/"), &prompt, |l| {
            lines.push(l.trim().to_string());
            Ok(l.trim() == "end")
        });
        tokio::time::timeout(Duration::from_secs(10), run).await.expect("blocked").unwrap();
        assert_eq!(lines, ["300000", "end"]);
    }
}
