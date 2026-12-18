//! Reading a pack's files from disk, on a thread of its own, so that a slow disk
//! never holds a frame.

use std::fs::File;
use std::io::{ErrorKind, Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::mpsc::{channel, Sender};

use placewright_pack::bundle::{Trailer, TRAILER_LEN};
use placewright_pack::{Answer, Fetch, FetchError, Reply, Span};

/// A [`Fetch`] for files: a location is a path. Reads run in order on one thread,
/// which ends when this is dropped.
pub struct FileFetch {
    asks: Sender<(String, Option<Span>, Reply)>,
}

impl FileFetch {
    /// Reads files as they are.
    pub fn new() -> FileFetch {
        FileFetch::with_base(0)
    }

    /// Reads a pack attached to the end of a file, such as an executable: every span
    /// is counted from where the pack starts. Fails if the file does not end with a
    /// pack.
    pub fn attached(path: &Path) -> Result<FileFetch, String> {
        let mut file = File::open(path)
            .map_err(|error| format!("cannot open `{}`: {error}", path.display()))?;
        let len = file.metadata().map_err(|error| error.to_string())?.len();
        let tail = read_span(&mut file, Span::Last { len: TRAILER_LEN })
            .map_err(|error| format!("cannot read `{}`: {error}", path.display()))?;
        let trailer = Trailer::read(&tail)
            .filter(|trailer| trailer.pack_len <= len)
            .ok_or_else(|| format!("`{}` holds no pack", path.display()))?;
        Ok(FileFetch::with_base(len - trailer.pack_len))
    }

    fn with_base(base: u64) -> FileFetch {
        let (asks, taken) = channel::<(String, Option<Span>, Reply)>();
        std::thread::Builder::new()
            .name("pack files".to_owned())
            .spawn(move || {
                for (location, span, reply) in taken {
                    let span = span.map(|span| match span {
                        Span::At { start, len } => Span::At {
                            start: start + base,
                            len,
                        },
                        last => last,
                    });
                    reply.send(read(&location, span));
                }
            })
            .expect("a thread can be started");
        FileFetch { asks }
    }
}

impl Default for FileFetch {
    fn default() -> Self {
        FileFetch::new()
    }
}

impl Fetch for FileFetch {
    fn fetch(&mut self, location: &str, span: Option<Span>, reply: Reply) {
        if let Err(error) = self.asks.send((location.to_owned(), span, reply)) {
            let (_, _, reply) = error.0;
            reply.send(Err(FetchError::Failed(
                "the file reader stopped".to_owned(),
            )));
        }
    }
}

fn read(location: &str, span: Option<Span>) -> Answer {
    let mut file = File::open(location).map_err(|error| match error.kind() {
        ErrorKind::NotFound => FetchError::NotFound,
        _ => FetchError::Failed(error.to_string()),
    })?;
    match span {
        None => {
            let mut bytes = Vec::new();
            file.read_to_end(&mut bytes)
                .map_err(|error| FetchError::Failed(error.to_string()))?;
            Ok(bytes)
        }
        Some(span) => read_span(&mut file, span),
    }
}

fn read_span(file: &mut File, span: Span) -> Answer {
    let failed = |error: std::io::Error| FetchError::Failed(error.to_string());
    let len = file.metadata().map_err(failed)?.len();
    let (start, want) = match span {
        Span::At { start, len } => (start, len),
        Span::Last { len: want } => (len.saturating_sub(want), want.min(len)),
    };
    file.seek(SeekFrom::Start(start)).map_err(failed)?;
    let mut bytes = Vec::new();
    file.take(want).read_to_end(&mut bytes).map_err(failed)?;
    if (bytes.len() as u64) < want {
        return Err(FetchError::Truncated {
            expected: want,
            got: bytes.len() as u64,
        });
    }
    Ok(bytes)
}
