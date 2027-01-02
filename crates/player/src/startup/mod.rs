//! Startup: the command line, the files it names, and the roles wired and handed to the
//! window.

#[cfg(target_os = "android")]
mod android;
mod files;
pub(crate) mod locale;
pub(crate) mod options;
pub(crate) mod run;
#[cfg(not(target_os = "android"))]
pub(crate) mod serve;
