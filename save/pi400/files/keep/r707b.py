p = "redox-rt/src/proc.rs"
s = open(p).read()
old = s[s.index("pub fn fork_inner(initial_rsp"):s.index("    let (cur_filetable_fd, new_filetable_fd, new_proc_fd, new_thr_fd, new_pid);")]
new = '''pub fn fork_inner(initial_rsp: *mut usize, args: &ForkArgs) -> Result<usize> {
    let mut child = None;
    let result = fork_inner_steps(initial_rsp, args, &mut child);
    // procmgr created the child before the steps that can fail (file table copy, address
    // space clone: ENOMEM, EMFILE). It never started; end it and reap it here, or it stays
    // in the process list for good and a later waitpid(-1) of the caller would get it
    // (redox-rpi#707). kill() through procmgr refuses a process whose signal handler is not
    // set up yet, so the child's only thread is killed through its status handle; procmgr
    // then sees the thread die and the process exit.
    if let (Err(_), Some((pid, status_fd)), ForkArgs::Managed) = (&result, child, args) {
        if write_usizes(&status_fd, [syscall::flag::ContextVerb::ForceKill as usize]).is_ok() {
            let mut status = 0;
            let _ = crate::sys::sys_waitpid(
                crate::sys::WaitpidTarget::SingleProc { pid },
                &mut status,
                WaitFlags::empty(),
            );
        }
    }
    result
}

fn fork_inner_steps(
    initial_rsp: *mut usize,
    args: &ForkArgs,
    child: &mut Option<(usize, FdGuardUpper)>,
) -> Result<usize> {
'''
s = s.replace(old, new)
old = "        *child_pid = Some(pid);\n"
assert s.count(old) == 1
s = s.replace(old, "        *child = Some((pid, new_thr_fd.dup_into_upper(b\"status\")?));\n")
s = s.replace("use redox_protocols::protocol::{O_CLOEXEC, ProcCall, ProcKillTarget, SIGKILL, ThreadCall, WaitFlags};",
              "use redox_protocols::protocol::{O_CLOEXEC, ProcCall, ThreadCall, WaitFlags};")
open(p, "w").write(s)
