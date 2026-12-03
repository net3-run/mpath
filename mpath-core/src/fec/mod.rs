//! Fixed-block systematic Reed-Solomon GF(256) forward error correction.
//!
//! Uses polynomial `0x11D` (`x^8 + x^4 + x^3 + x^2 + 1`, primitive element `2`)
//! with compile-time nibble split lookup tables vectorized via `fearless_simd`.
//! Strictly bounded systematic block coding (`1 <= K <= 16`, `0 <= R <= 2`):
//! parity 0 is pure XOR (`c_i = 1`), parity 1 uses distinct Vandermonde powers
//! `c_i = alpha^i`. Any 1 or 2 lost symbols in a block recover in closed form.

mod decode;
mod encode;
mod frame;
mod gf;

pub use decode::FecDecoder;
pub use encode::FecEncoder;
pub use frame::{FEC_MAX_DATA, FEC_MAX_PARITY, FecParityFrame, decode_recovered_sym};
pub use gf::{gf_inv, gf_mul, gf_mul_xor_slice, gf_scale_in_place};
