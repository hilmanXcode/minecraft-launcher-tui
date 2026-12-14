//! Error type shared by every client call.

use std::fmt;

/// Convenient alias for `Result<T, optifine_api::Error>`.
pub type Result<T> = std::result::Result<T, Error>;

/// Everything that can go wrong while talking to optifine.net.
#[derive(Debug)]
#[non_exhaustive]
pub enum Error {
    /// Network, TLS, timeout or body-decoding failure.
    Http(reqwest::Error),
    /// The server answered with a non-success status.
    Status {
        /// Requested URL.
        url: String,
        /// HTTP status code.
        status: u16,
    },
    /// The downloads page could not be understood (site layout changed, or an
    /// error page was returned instead).
    UnexpectedPage {
        /// What was being parsed.
        what: &'static str,
    },
    /// The `adloadx` page did not contain a `downloadx?…&x=<token>` link. The
    /// site sometimes withholds it for rate-limited clients; retry later.
    TokenMissing {
        /// File that was requested.
        file: String,
    },
    /// `downloadx` answered with something that is not a `.jar`.
    NotAJar {
        /// File that was requested.
        file: String,
        /// First bytes of the body, useful for logs.
        detail: String,
    },
    /// A file could not be written, or its parent folder could not be created.
    Io(std::io::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Http(e) => write!(f, "HTTP error: {e}"),
            Error::Status { url, status } => write!(f, "server returned {status} for {url}"),
            Error::UnexpectedPage { what } => write!(f, "could not parse {what} from optifine.net"),
            Error::TokenMissing { file } => write!(
                f,
                "download link for {file} was missing (the site may be rate limiting; retry later)"
            ),
            Error::NotAJar { file, detail } => {
                write!(f, "optifine.net did not return a jar for {file}: {detail}")
            }
            Error::Io(e) => write!(f, "I/O error: {e}"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::Http(e) => Some(e),
            Error::Io(e) => Some(e),
            _ => None,
        }
    }
}

impl From<reqwest::Error> for Error {
    fn from(e: reqwest::Error) -> Self {
        Error::Http(e)
    }
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e)
    }
}
