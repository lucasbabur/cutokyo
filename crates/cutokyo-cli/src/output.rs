//! Terminal output that survives a reader closing the pipe, as `cutokyo … | head` does.
//! The standard macros panic there, which left a crash record behind.

use std::{
    fmt::Arguments,
    io::{self, ErrorKind, Write as _},
};

/// Writes to stdout. A closed pipe is not an error; any other failure must not pass as success.
pub(crate) fn write_out(text: Arguments<'_>) {
    let mut stdout = io::stdout().lock();
    if let Err(error) = stdout.write_fmt(text).and_then(|()| stdout.flush()) {
        assert!(
            error.kind() == ErrorKind::BrokenPipe,
            "failed printing to stdout: {error}"
        );
    }
}

/// Writes to stderr, where there is nowhere left to report a failure.
pub(crate) fn write_err(text: Arguments<'_>) {
    let _unreported = io::stderr().lock().write_fmt(text);
}

macro_rules! out {
    ($($text:tt)*) => { $crate::output::write_out(format_args!($($text)*)) };
}
macro_rules! outln {
    () => { $crate::output::write_out(format_args!("\n")) };
    ($($text:tt)*) => { $crate::output::write_out(format_args!("{}\n", format_args!($($text)*))) };
}
macro_rules! errln {
    ($($text:tt)*) => { $crate::output::write_err(format_args!("{}\n", format_args!($($text)*))) };
}
pub(crate) use {errln, out, outln};
