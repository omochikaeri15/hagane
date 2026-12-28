#[cfg(feature = "source")]
pub mod changelog;
#[cfg(feature = "source")]
pub mod github;
#[cfg(any(feature = "source", feature = "addons", feature = "seedtrack"))]
pub(crate) mod http;
