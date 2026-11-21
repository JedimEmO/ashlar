//! A cook's tangents, shared by the crate's tests.

use ashlar::TangentInput;

/// The same tangent for every vertex, for a test that cooks a building and
/// reads back nothing a tangent decides.
#[allow(clippy::unnecessary_wraps, reason = "the signature the cook asks for")]
pub fn flat_tangents(input: &TangentInput<'_>) -> Result<Vec<[f32; 4]>, String> {
    Ok(vec![[1.0, 0.0, 0.0, 1.0]; input.positions.len()])
}
