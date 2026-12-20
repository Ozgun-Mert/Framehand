//! Framehand core.
//!
//! The project store, timeline model, command log, media service, compositor,
//! encoder, memory service, validator, job queue and agent drivers live here.
//! See `plan/PLAN.md` section 4 for the architecture.

/// Crate version, as set in `Cargo.toml`.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_is_set() {
        assert!(!VERSION.is_empty());
    }
}
