//! Running programs, from the output of `ps`, and ending them.

use std::process::Command;
use std::thread::sleep;
use std::time::Duration;

/// Process numbers of a program, by its file name.
pub fn find(program: &str) -> Result<Vec<i32>, String> {
    let output = Command::new("ps").output().map_err(|err| format!("ps: {err}"))?;
    Ok(parse(&String::from_utf8_lossy(&output.stdout), program))
}

/// `ps` prints one line per thread: the process number first, the program last.
fn parse(ps: &str, program: &str) -> Vec<i32> {
    let mut found: Vec<i32> = ps
        .lines()
        .filter(|line| line.split_whitespace().last().map(file_name) == Some(file_name(program)))
        .filter_map(|line| line.split_whitespace().next()?.parse().ok())
        .collect();
    found.sort_unstable();
    found.dedup();
    found
}

fn file_name(path: &str) -> &str {
    path.rsplit("/").next().unwrap_or(path)
}

/// Ends a program: SIGTERM, and SIGKILL when it is still there after 3 s.
/// Says whether it was running.
pub fn stop(program: &str) -> Result<bool, String> {
    if find(program)?.is_empty() {
        return Ok(false);
    }
    for signal in [libc::SIGTERM, libc::SIGKILL] {
        for pid in find(program)? {
            // SAFETY: kill takes two numbers and touches no memory of ours.
            unsafe { libc::kill(pid, signal) };
        }
        for _ in 0..15 {
            if find(program)?.is_empty() {
                return Ok(true);
            }
            sleep(Duration::from_millis(200));
        }
    }
    Err(format!("{program} does not end"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_each_process_once() {
        let ps = "PID   EUID  EGID  STAT  CPU   AFFINITY TIME        MEM     NAME\n\
                  55    0     0     UB    #1    F        00:00:00.06 1.13 MB /usr/bin/bcm2835-btuartd\n\
                  56    0     0     UB    #1    F        00:00:00.06 1.13 MB /usr/bin/btd\n\
                  56    0     0     US    #2    F        00:00:00.06 1.13 MB /usr/bin/btd\n";
        assert_eq!(parse(ps, "btd"), [56]);
        assert_eq!(parse(ps, "/usr/bin/btd"), [56]);
        assert_eq!(parse(ps, "td"), [0; 0]);
    }
}
