//! Domain types shared across Kiln.
//!
//! Phase 0 only defines the validated names that later modules (sites, DNS, certificates)
//! build on. Everything here is pure and platform independent.

mod constraint;
mod names;

pub use constraint::php_allows;
pub use names::{HostName, NameError, Tld};
