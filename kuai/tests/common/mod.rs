use std::io::{self, Write};
use std::path::Path;
use std::process::{Command, ExitStatus, Stdio};
use std::thread;
use std::time::{Duration, Instant};

pub fn kuai() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_kuai"));
    command.env("NO_COLOR", "1").env("NO_GRAPHICS", "1");
    command
}

pub fn run(
    command: &mut Command,
    path: &Path,
    input: Option<String>,
) -> (ExitStatus, String, String) {
    let mut child = command
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap_or_else(|error| panic!("{}: {error}", path.display()));

    let writer = input.map(|source| {
        let mut stdin = child.stdin.take().unwrap();
        thread::spawn(move || stdin.write_all(source.as_bytes()))
    });
    // Drain both pipes while waiting so a long diagnostic cannot block the child.
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    let out = thread::spawn(move || io::read_to_string(stdout).unwrap());
    let err = thread::spawn(move || io::read_to_string(stderr).unwrap());
    let start = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if start.elapsed() >= Duration::from_secs(10) {
            child.kill().unwrap();
            child.wait().unwrap();
            panic!("{} timed out", path.display());
        }
        thread::sleep(Duration::from_millis(5));
    };
    if let Some(writer) = writer {
        writer.join().unwrap().unwrap();
    }
    let stdout = out.join().unwrap().replace("\r\n", "\n");
    let stderr = err.join().unwrap().replace("\r\n", "\n");
    (status, stdout, stderr)
}
