//! Developer utilities for Blur (GPUI-free, pure Rust).
//!
//! Provides blocking HTTP requests, JSON formatting/minification/validation/querying,
//! regex testing, base64/URL/hex encoding, UUID v4/v7 generation, timestamp parsing,
//! CSS colour parsing & WCAG contrast, line diffs, CLI-backed SQL execution, and
//! Python interpreter / project detection for the Python-focused IDE.

pub mod color;
pub mod diff;
pub mod encoding;
pub mod http;
pub mod ids;
pub mod json;
pub mod python;
pub mod regex_tester;
pub mod sql;
pub mod time;
