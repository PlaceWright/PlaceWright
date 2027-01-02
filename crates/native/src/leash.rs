//! A program that ends when this one does, however this one ends: with all the programs it
//! has started itself, and also where this one is killed and can do nothing more.
//!
//! On Windows it is in a job of ours, whose end Windows makes the end of all in it. Elsewhere
//! it is in a process group of its own, beside a shell that waits for a pipe from this process
//! to close and then kills the group.

use std::ffi::OsStr;
use std::io;
use std::process::{Child, Command};

/// What [`start`] gives. Dropping it ends the program.
pub struct Leashed {
    child: Child,
    hold: Option<system::Hold>,
}

/// A command for `program`, to be given to [`start`]. Its arguments, folder and output are
/// the caller's to set; its input is empty.
pub fn command(program: impl AsRef<OsStr>) -> Command {
    system::command(program.as_ref())
}

/// Starts what [`command`] made.
pub fn start(command: &mut Command) -> io::Result<Leashed> {
    let mut child = command.spawn()?;
    match system::hold(&mut child) {
        Ok(hold) => Ok(Leashed {
            child,
            hold: Some(hold),
        }),
        Err(why) => {
            // It would outlive this process.
            let _ = child.kill();
            let _ = child.wait();
            Err(why)
        }
    }
}

impl Leashed {
    /// The program, to read its output and ask whether it has ended.
    pub fn child(&mut self) -> &mut Child {
        &mut self.child
    }
}

impl Drop for Leashed {
    fn drop(&mut self) {
        drop(self.hold.take());
        // Where the hold did not end it, as is not to be expected.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(unix)]
mod system {
    use std::ffi::OsStr;
    use std::io;
    use std::os::unix::process::CommandExt;
    use std::process::{Child, ChildStdin, Command, Stdio};

    /// The pipe's end in this process: the system closes it when the process ends.
    pub type Hold = ChildStdin;

    /// The shell becomes the program, which has neither the pipe nor an input. What waits for
    /// the pipe has no output of the program's, so that that ends with the program.
    const SCRIPT: &str = "exec 3<&0 </dev/null
(cat <&3; kill -KILL 0) >/dev/null 2>&1 &
exec \"$@\" 3<&-";

    pub fn command(program: &OsStr) -> Command {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", SCRIPT, "sh"]).arg(program);
        command.process_group(0).stdin(Stdio::piped());
        command
    }

    pub fn hold(child: &mut Child) -> io::Result<Hold> {
        let pipe = child.stdin.take();
        pipe.ok_or_else(|| io::Error::other("the program was started with no pipe"))
    }
}

/// Windows is asked through `windows-sys`. Calling a foreign function is `unsafe`, which the
/// workspace denies; it is allowed in this module alone, and each block says why it is sound.
#[cfg(windows)]
#[allow(unsafe_code)]
mod system {
    use std::ffi::OsStr;
    use std::io;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use std::process::{Child, Command, Stdio};
    use std::ptr;

    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
        SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };

    /// The job. This is the one handle to it, which Windows closes when the process ends.
    pub type Hold = OwnedHandle;

    pub fn command(program: &OsStr) -> Command {
        let mut command = Command::new(program);
        command.stdin(Stdio::null());
        command
    }

    pub fn hold(child: &mut Child) -> io::Result<Hold> {
        // SAFETY: a job with no name and the usual rights, which takes no pointer.
        let job = unsafe { CreateJobObjectW(ptr::null(), ptr::null()) };
        if job.is_null() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: the handle is new, and nothing else has it.
        let job = unsafe { OwnedHandle::from_raw_handle(job) };
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        // SAFETY: the limits outlive the call, which is told their kind and their size.
        let set = unsafe {
            SetInformationJobObject(
                job.as_raw_handle(),
                JobObjectExtendedLimitInformation,
                ptr::from_ref(&limits).cast(),
                size_of_val(&limits) as u32,
            )
        };
        // SAFETY: both handles are open, and the process is the child's own.
        if set == 0
            || unsafe { AssignProcessToJobObject(job.as_raw_handle(), child.as_raw_handle()) } == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(job)
    }
}

#[cfg(not(any(unix, windows)))]
mod system {
    use std::ffi::OsStr;
    use std::io;
    use std::process::{Child, Command};

    pub type Hold = ();

    pub fn command(program: &OsStr) -> Command {
        Command::new(program)
    }
    pub fn hold(_: &mut Child) -> io::Result<Hold> {
        Err(io::ErrorKind::Unsupported.into())
    }
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader, Read};
    use std::process::Stdio;
    use std::time::Duration;

    use super::*;

    /// Says which of the three programs of the test this is: each is this test again.
    const PART: &str = "PLACEWRIGHT_TEST_LEASH";

    fn again(mut command: Command, part: &str) -> Command {
        command
            .args([
                "--exact",
                "leash::tests::it_ends_with_what_it_started_when_its_starter_is_killed",
                "--nocapture",
            ])
            .env(PART, part);
        command
    }

    /// The starter leashes a program, which starts another and both wait for ever. All three
    /// hold the one pipe, which ends only when the last of them has.
    #[test]
    fn it_ends_with_what_it_started_when_its_starter_is_killed() {
        let this = std::env::current_exe().unwrap();
        match std::env::var(PART).as_deref() {
            Ok("starter") => {
                let mut leashed = start(&mut again(command(&this), "program")).unwrap();
                leashed.child().wait().unwrap();
            }
            Ok("program") => {
                let mut below = again(Command::new(&this), "below").spawn().unwrap();
                below.wait().unwrap();
            }
            Ok(_) => {
                println!("all there");
                // Long enough to be seen, and not for ever if the test fails.
                std::thread::sleep(Duration::from_secs(60));
            }
            Err(_) => {
                let mut starter = again(Command::new(&this), "starter");
                let mut starter = starter.stdout(Stdio::piped()).spawn().unwrap();
                let mut said = BufReader::new(starter.stdout.take().unwrap());
                let mut line = String::new();
                while !line.contains("all there") {
                    line.clear();
                    assert_ne!(said.read_line(&mut line).unwrap(), 0, "it ended early");
                }
                starter.kill().unwrap();
                starter.wait().unwrap();
                let began = std::time::Instant::now();
                said.read_to_string(&mut line).unwrap();
                assert!(began.elapsed() < Duration::from_secs(30), "they lived on");
            }
        }
    }
}
