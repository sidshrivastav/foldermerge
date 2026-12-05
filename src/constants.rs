//! Defines the display unit conversion used for file sizes.

/// Number of bytes in one binary kibibyte.
const BYTES_PER_KIB: u16 = 1024;

/// Converts a raw byte count to a fractional number of kibibytes for display.
///
/// Floating-point conversion can round large inputs. Use the original byte
/// count for comparisons and other exact calculations.
pub fn bytes_to_kib(bytes: u64) -> f64 {
    bytes as f64 / f64::from(BYTES_PER_KIB)
}
