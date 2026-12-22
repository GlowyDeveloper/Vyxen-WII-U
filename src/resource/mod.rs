use core::any::Any;

use crate::error::Error;

pub mod audio;
pub mod color;
pub mod font;
pub mod text;
pub mod texture;
pub mod video;

/// Represents a resource that can be loaded.
pub trait Resource: Sized {
    fn as_any(&self) -> &dyn Any;
    fn load(data: &[u8]) -> Result<Self, Error>;
}

/// Loads a resource from a byte array.
///
/// # Examples
/// ```rust, ignore
/// use vyxen::{Texture, load_bytes};
///
/// let bytes = include_bytes!("test-img.png");
///
/// let texture = load_bytes::<Texture>(bytes).unwrap();
/// ```
///
/// # Errors
///
/// Returns an error if the data could not be parsed.
pub fn load_data<T: Resource>(data: &[u8]) -> Result<T, Error> {
    T::load(data)
}
