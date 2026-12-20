use display::Picture;
use exact_plan::Value;
use std::sync::{Arc, Mutex};

/// A worker hands the painter a single snapshot. The resource reply carries
/// its key. The painter retains the pixels until the image unmounts.
#[derive(Clone, Default)]
pub struct PicturePreview(Arc<Mutex<Option<(String, Picture)>>>);

impl PicturePreview {
    /// The Contract record shared by file and embedded image resources.
    pub fn record(&self, bytes: &[u8]) -> Result<Value, String> {
        let (key, width, height) = self.publish(bytes)?;
        Ok(Value::record(vec![
            key.into(),
            Value::Number(width as f64),
            Value::Number(height as f64),
        ]))
    }

    #[cfg(feature = "embedded-pictures")]
    pub fn embedded(&self, encoded: &str) -> Result<Value, String> {
        use base64::{engine::general_purpose::STANDARD, Engine};
        if encoded.len() > 1 << 20 {
            return Err("Encoded image exceeds 1 MiB".into());
        }
        let bytes = STANDARD
            .decode(encoded)
            .map_err(|_| "Invalid base64 image")?;
        self.record(&bytes)
    }

    /// Decode authorized bytes on a serial worker. Return the opaque image
    /// source and the oriented dimensions before scaling.
    pub fn publish(&self, bytes: &[u8]) -> Result<(String, u32, u32), String> {
        let exact_linux_api::Raster {
            width,
            height,
            rgba,
        } = exact_linux_api::raster(bytes)?;
        let image = image::RgbaImage::from_raw(width, height, rgba).ok_or("Invalid raster")?;
        let edge = width.max(height);
        let image = if edge > 1024 {
            let fit = |n: u32| ((n * 1024 + edge / 2) / edge).max(1);
            image::imageops::thumbnail(&image, fit(width), fit(height))
        } else {
            image
        };
        let picture = Picture {
            width: image.width(),
            height: image.height(),
            pixels: image.pixels().map(|p| u32::from_be_bytes(p.0)).collect(),
        };
        let key = format!("{:016x}", getrandom::u64().map_err(|e| e.to_string())?);
        *self.0.lock().unwrap() = Some((key.clone(), picture));
        Ok((key, width, height))
    }

    pub(crate) fn take(&self, source: &str) -> Option<Picture> {
        let mut slot = self.0.lock().unwrap();
        if slot.as_ref()?.0 != source {
            return None;
        }
        slot.take().map(|(_, picture)| picture)
    }
}
