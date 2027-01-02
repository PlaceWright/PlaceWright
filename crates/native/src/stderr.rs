//! This process's standard error, taken: what anything in the process writes there comes
//! out of a pipe instead, for it to be kept as well as shown. Where it went before is a
//! [`Terminal`], which whoever reads the pipe writes on to.
//!
//! A program that is killed loses what is still in the pipe, so the pipe must be read at
//! once, by a thread that waits for nothing else.

use std::io::{self, IsTerminal, PipeReader};

/// Standard error as it is from [`take`] on. It goes back to where it went when this is
/// dropped, and the pipe then ends.
pub struct Taken {
    before: system::Kept,
    // Gone after standard error no longer leads here.
    _writer: system::Writer,
}

/// Where standard error went before it was taken.
pub struct Terminal(system::Kept);

/// Takes standard error. It can be taken again once it is given back.
pub fn take() -> io::Result<(Taken, PipeReader, Terminal)> {
    let (reader, writer) = io::pipe()?;
    let terminal = Terminal(system::now()?);
    let taken = Taken {
        before: system::now()?,
        _writer: system::lead_to(writer)?,
    };
    Ok((taken, reader, terminal))
}

/// Whether standard error is a terminal that takes the codes for colours, which Windows'
/// console is set to do here.
pub fn shows_colour() -> bool {
    io::stderr().is_terminal() && system::take_codes()
}

/// Has standard error lead nowhere, for a process whose reader of it is gone: writing there
/// would fail, which ends a program that did not expect it.
pub fn to_nowhere() {
    // What fails here is nobody's to hear.
    let _ = system::to_nowhere();
}

/// The same for standard output and standard error both.
pub fn all_to_nowhere() {
    to_nowhere();
    let _ = system::output_to_nowhere();
}

impl Terminal {
    /// Writes all of it, which may wait for whoever reads it. Text on Windows' console is
    /// shown as the text it is.
    pub fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        system::write(&mut self.0, bytes)
    }
}

impl Drop for Taken {
    fn drop(&mut self) {
        if let Err(error) = system::lead_back(&self.before) {
            eprintln!("warning: standard error is not given back: {error}");
        }
    }
}

#[cfg(unix)]
mod system {
    use std::fs::File;
    use std::io::{self, PipeWriter, Write};

    /// Another name for what standard error is.
    pub type Kept = File;
    /// The pipe is standard error itself, so nothing else is held.
    pub type Writer = ();

    pub fn now() -> io::Result<Kept> {
        let copy = rustix::io::fcntl_dupfd_cloexec(rustix::stdio::stderr(), 3)?;
        Ok(File::from(copy))
    }

    pub fn lead_to(writer: PipeWriter) -> io::Result<Writer> {
        Ok(rustix::stdio::dup2_stderr(&writer)?)
    }

    pub fn lead_back(before: &Kept) -> io::Result<()> {
        Ok(rustix::stdio::dup2_stderr(before)?)
    }

    pub fn to_nowhere() -> io::Result<()> {
        lead_back(&File::options().write(true).open("/dev/null")?)
    }

    pub fn output_to_nowhere() -> io::Result<()> {
        let nowhere = File::options().write(true).open("/dev/null")?;
        Ok(rustix::stdio::dup2_stdout(&nowhere)?)
    }

    pub fn take_codes() -> bool {
        true
    }

    pub fn write(to: &mut Kept, bytes: &[u8]) -> io::Result<()> {
        to.write_all(bytes)
    }
}

/// Windows is asked through `windows-sys`. Calling a foreign function is `unsafe`, which
/// the workspace denies; it is allowed in this module alone, and each block says why it is
/// sound.
#[cfg(windows)]
#[allow(unsafe_code)]
mod system {
    use std::io::{self, PipeWriter};
    use std::os::windows::io::AsRawHandle;
    use std::ptr;

    use windows_sys::Win32::Foundation::{HANDLE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::WriteFile;
    use windows_sys::Win32::System::Console::{
        GetConsoleMode, GetStdHandle, SetConsoleMode, SetStdHandle, WriteConsoleW,
        ENABLE_VIRTUAL_TERMINAL_PROCESSING, STD_ERROR_HANDLE, STD_OUTPUT_HANDLE,
    };

    /// The most of a text handed to the console at once, in UTF-16's units.
    const MOST_UNITS: usize = 8 * 1024;

    pub struct Kept {
        /// Of the process's own standard error, which is open as long as the process, or
        /// null where it has none.
        handle: HANDLE,
        is_console: bool,
    }

    // SAFETY: a handle names a thing of the system's, which takes writes from any thread.
    unsafe impl Send for Kept {}

    /// The end that standard error leads to, which is open until it leads back.
    pub type Writer = PipeWriter;

    pub fn now() -> io::Result<Kept> {
        // SAFETY: the call reads a value of the process's own.
        let handle = unsafe { GetStdHandle(STD_ERROR_HANDLE) };
        if handle == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        let mut mode = 0;
        // SAFETY: the number written to is this function's own, and the call refuses a
        // handle that is no console's.
        let is_console = unsafe { GetConsoleMode(handle, &mut mode) } != 0;
        Ok(Kept { handle, is_console })
    }

    fn set(handle: HANDLE) -> io::Result<()> {
        // SAFETY: the call keeps the handle as a number. What it names is open for as long
        // as it is standard error: see `Writer` and `Kept`.
        match unsafe { SetStdHandle(STD_ERROR_HANDLE, handle) } {
            0 => Err(io::Error::last_os_error()),
            _ => Ok(()),
        }
    }

    pub fn lead_to(writer: PipeWriter) -> io::Result<Writer> {
        set(writer.as_raw_handle())?;
        Ok(writer)
    }

    pub fn lead_back(before: &Kept) -> io::Result<()> {
        set(before.handle)
    }

    pub fn to_nowhere() -> io::Result<()> {
        // A process may have no standard error, and what it writes there is then dropped.
        set(ptr::null_mut())
    }

    pub fn output_to_nowhere() -> io::Result<()> {
        // SAFETY: the call keeps a number, and no handle is one a process may have here.
        match unsafe { SetStdHandle(STD_OUTPUT_HANDLE, ptr::null_mut()) } {
            0 => Err(io::Error::last_os_error()),
            _ => Ok(()),
        }
    }

    pub fn take_codes() -> bool {
        let Ok(Kept { handle, .. }) = now() else {
            return false;
        };
        let mut mode = 0;
        // SAFETY: as in `now`.
        if unsafe { GetConsoleMode(handle, &mut mode) } == 0 {
            // A terminal that is no console of Windows', as Git Bash's is, takes them.
            return true;
        }
        // SAFETY: the call takes numbers, and refuses what it does not know.
        unsafe { SetConsoleMode(handle, mode | ENABLE_VIRTUAL_TERMINAL_PROCESSING) != 0 }
    }

    pub fn write(to: &mut Kept, bytes: &[u8]) -> io::Result<()> {
        if to.handle.is_null() {
            return Ok(());
        }
        if !to.is_console {
            return write_all(bytes, |rest| {
                let length = u32::try_from(rest.len()).unwrap_or(u32::MAX);
                let mut wrote = 0;
                // SAFETY: the bytes outlive the call and are as many as it is told or more,
                // and the number written to is this function's own.
                let done = unsafe {
                    WriteFile(
                        to.handle,
                        rest.as_ptr(),
                        length,
                        &mut wrote,
                        ptr::null_mut(),
                    )
                };
                (done, wrote)
            });
        }
        let units: Vec<u16> = String::from_utf8_lossy(bytes).encode_utf16().collect();
        write_all(&units, |rest| {
            let length = rest.len().min(MOST_UNITS) as u32;
            let mut wrote = 0;
            // SAFETY: as above, with the units of a text in the place of bytes.
            let done =
                unsafe { WriteConsoleW(to.handle, rest.as_ptr(), length, &mut wrote, ptr::null()) };
            (done, wrote)
        })
    }

    /// Writes with `write`, which says whether it could and how many it took, until all is
    /// written.
    fn write_all<T>(all: &[T], mut write: impl FnMut(&[T]) -> (i32, u32)) -> io::Result<()> {
        let mut rest = all;
        while !rest.is_empty() {
            match write(rest) {
                (0, _) => return Err(io::Error::last_os_error()),
                (_, 0) => return Err(io::ErrorKind::WriteZero.into()),
                (_, wrote) => rest = &rest[wrote as usize..],
            }
        }
        Ok(())
    }
}

#[cfg(not(any(unix, windows)))]
mod system {
    use std::io::{self, PipeWriter};

    pub struct Kept;
    pub type Writer = PipeWriter;

    pub fn now() -> io::Result<Kept> {
        Err(io::ErrorKind::Unsupported.into())
    }
    pub fn lead_to(writer: PipeWriter) -> io::Result<Writer> {
        Ok(writer)
    }
    pub fn lead_back(_: &Kept) -> io::Result<()> {
        Ok(())
    }
    pub fn to_nowhere() -> io::Result<()> {
        Ok(())
    }
    pub fn output_to_nowhere() -> io::Result<()> {
        Ok(())
    }
    pub fn take_codes() -> bool {
        false
    }
    pub fn write(_: &mut Kept, _: &[u8]) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::io::Read;
    use std::process::{Command, Stdio};

    use super::*;

    /// A test's own process has its standard error shared with the others, so it is taken in
    /// another: this test again, told so by a variable.
    const INSIDE: &str = "PLACEWRIGHT_TEST_TAKES_STDERR";

    #[test]
    fn it_is_taken_given_back_and_taken_again() {
        if std::env::var_os(INSIDE).is_some() {
            return inside();
        }
        let told = Command::new(std::env::current_exe().unwrap())
            .args(["it_is_taken_given_back_and_taken_again", "--nocapture"])
            .env(INSIDE, "1")
            .stdout(Stdio::null())
            .output()
            .unwrap();
        let wrote = String::from_utf8_lossy(&told.stderr);
        assert!(told.status.success(), "{wrote}");
        for expected in [
            "before\n",
            "kept: taken 1\n",
            "between\n",
            "kept: taken 2\n",
        ] {
            assert_eq!(wrote.matches(expected).count(), 1, "{wrote}");
        }
        assert!(!wrote.contains("\ntaken"), "{wrote}");
        assert!(!wrote.contains("nobody"), "{wrote}");
    }

    fn inside() {
        eprintln!("before");
        for turn in 1..=2 {
            let (taken, mut reader, mut terminal) = take().unwrap();
            eprintln!("taken {turn}");
            drop(taken);
            if turn == 1 {
                eprintln!("between");
            }
            // It ends, as nothing leads to it any more.
            let mut text = String::new();
            reader.read_to_string(&mut text).unwrap();
            terminal.write(format!("kept: {text}").as_bytes()).unwrap();
        }
        to_nowhere();
        eprintln!("nobody");
    }
}
