//! What a copy of the Select tool's drawing offers other applications beside our own: a PNG and
//! an SVG of it, drawn by cairo from its strokes, texts and pictures as the file draws them, on a
//! worker once an application asks for one, so a copy itself costs nothing: a 12-megapixel
//! photo's PNG takes 1.6 s to reach a reader in the app, where cairo's own writer took 4.8 to 5.3 s
//! (AMCOMP, 2026-12-23). A lone photo showing as its file does is offered as that JPEG too, its
//! bytes as the PDF holds them ([`Clip::jpeg`]).

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use accent_core::pdf::{BASELINE, Clip, LEADING, PADDING, Picture, Rect};
use accent_core::recolour;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{cairo, gdk, gio, glib};
use librsvg_rebind::prelude::*;

/// Pixels per page point of the PNG: twice 96 an inch, as a diagram's Export as PNG is drawn to
/// be sharp on a display at twice the scale (`diagram::render::PNG_SCALE`).
const PNG_SCALE: f64 = 2.0 * 96.0 / 72.0;

/// What the picture is offered as, the PNG first (user decision 2026-11-03).
pub const PNG: &str = "image/png";
pub const JPEG: &str = "image/jpeg";
pub const SVG: &str = "image/svg+xml";

glib::wrapper! {
    /// The PNG and the SVG of a copy's `clips`, drawn when an application reads one, and a lone
    /// photo's JPEG.
    pub struct Copied(ObjectSubclass<imp::Copied>) @extends gdk::ContentProvider;
}

impl Copied {
    pub fn new(clips: Vec<Clip>) -> Copied {
        let copied: Copied = glib::Object::new();
        copied.imp().clips.replace(Arc::new(clips));
        copied
    }
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct Copied {
        pub clips: std::cell::RefCell<Arc<Vec<Clip>>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Copied {
        const NAME: &'static str = "AccentPdfCopied";
        type Type = super::Copied;
        type ParentType = gdk::ContentProvider;
    }

    impl ObjectImpl for Copied {}

    impl ContentProviderImpl for Copied {
        // Not as a texture, which would offer other applications every image type GDK writes a
        // texture as, and this gives none of them.
        fn formats(&self) -> gdk::ContentFormats {
            match lone_jpeg(&self.clips.borrow()) {
                Some((_, true)) => gdk::ContentFormats::new(&[PNG, JPEG, SVG]),
                // Past what GDK decodes for the PNG and the SVG, its own bytes are all there is.
                Some((_, false)) => gdk::ContentFormats::new(&[JPEG]),
                None => gdk::ContentFormats::new(&[PNG, SVG]),
            }
        }

        fn write_mime_type_future(
            &self,
            mime: &str,
            stream: &gio::OutputStream,
            priority: glib::Priority,
        ) -> Pin<Box<dyn Future<Output = Result<(), glib::Error>> + 'static>> {
            let (clips, mime, stream) = (
                self.clips.borrow().clone(),
                mime.to_string(),
                stream.clone(),
            );
            Box::pin(async move {
                let draw = move || match mime.as_str() {
                    PNG => png(&clips),
                    JPEG => lone_jpeg(&clips).map(|(jpeg, _)| jpeg.to_vec()),
                    SVG => svg(&clips),
                    _ => None,
                };
                let refused = || glib::Error::new(gio::IOErrorEnum::NotSupported, "nothing drawn");
                let bytes = (crate::work::off_thread("draw the copy", draw).await)
                    .flatten()
                    .ok_or_else(refused)?;
                match stream.write_all_future(bytes, priority).await {
                    Ok((_, _, None)) => Ok(()),
                    Ok((_, _, Some(e))) | Err((_, e)) => Err(e),
                }
            })
        }
    }
}

/// The JPEG of a copy that is one picture showing as its file does ([`Clip::jpeg`]), and whether
/// GDK decodes it for the PNG and the SVG, which it does up to [`recolour::MAX_PIXELS`].
fn lone_jpeg(clips: &[Clip]) -> Option<(&[u8], bool)> {
    let [clip @ Clip::Image { picture, .. }] = clips else {
        return None;
    };
    let decoded = u64::from(picture.width) * u64::from(picture.height) <= recolour::MAX_PIXELS;
    Some((clip.jpeg()?, decoded))
}

/// `clips` as a PNG, or `None` where cairo would not draw them. A picture alone goes in at its
/// own pixels, as it shows on the page.
pub fn png(clips: &[Clip]) -> Option<Vec<u8>> {
    let bounds = clips.iter().map(Clip::bounds).reduce(Rect::union)?;
    let scale = match clips {
        [Clip::Image { place, picture }] => {
            f64::from(picture.width) / f64::from(place[0].hypot(place[1]))
        }
        _ => PNG_SCALE,
    };
    let pixels = |side: f32| (f64::from(side) * scale).round().max(1.0) as i32;
    let (w, h) = (pixels(bounds.width()), pixels(bounds.height()));
    let mut surface = cairo::ImageSurface::create(cairo::Format::ARgb32, w, h).ok()?;
    draw(&cairo::Context::new(&surface).ok()?, clips, bounds, scale)?;
    let stride = surface.stride() as usize;
    encoded(&surface.data().ok()?, w, h, stride)
}

/// cairo's pixels, `w` × `h` at `stride`, as a PNG deflated by gdk-pixbuf at level 1, without
/// alpha where every pixel is opaque, as a photo's are. cairo's own writer deflates at zlib's
/// default, which took a 12-megapixel photo 2.4 to 5.3 s against 0.45 s, for 24.3 MB against 28.0
/// (AMCOMP, 2026-12-23).
fn encoded(data: &[u8], w: i32, h: i32, stride: usize) -> Option<Vec<u8>> {
    // Premultiplied ARGB in the machine's order, its alpha last in memory on a little-endian one.
    let opaque = (data.chunks_exact(stride))
        .all(|row| (row[..w as usize * 4].as_chunks::<4>().0.iter()).all(|px| px[3] == 255));
    let format = gdk::MemoryFormat::B8g8r8a8Premultiplied;
    let texture = gdk::MemoryTexture::new(w, h, format, &glib::Bytes::from(data), stride);
    let mut straight = gdk::TextureDownloader::new(&texture);
    straight.set_format(match opaque {
        true => gdk::MemoryFormat::R8g8b8,
        false => gdk::MemoryFormat::R8g8b8a8,
    });
    let (bytes, stride) = straight.download_bytes();
    let rgb = gtk::gdk_pixbuf::Colorspace::Rgb;
    let pixbuf = gtk::gdk_pixbuf::Pixbuf::from_bytes(&bytes, rgb, !opaque, 8, w, h, stride as i32);
    (pixbuf.save_to_bufferv("png", &[("compression", "1")]))
        .inspect_err(|e| tracing::warn!("the copy's PNG would not encode: {e}"))
        .ok()
}

/// `clips` as an SVG a point a unit, or `None` where cairo would not draw them.
pub fn svg(clips: &[Clip]) -> Option<Vec<u8>> {
    let bounds = clips.iter().map(Clip::bounds).reduce(Rect::union)?;
    let (w, h) = (f64::from(bounds.width()), f64::from(bounds.height()));
    let surface = cairo::SvgSurface::for_stream(w, h, Vec::<u8>::new()).ok()?;
    draw(&cairo::Context::new(&surface).ok()?, clips, bounds, 1.0)?;
    Some(
        *surface
            .finish_output_stream()
            .ok()?
            .downcast::<Vec<u8>>()
            .ok()?,
    )
}

/// `clips` onto `cr` at `scale` per page point, the top-left corner of `bounds` at its origin.
fn draw(cr: &cairo::Context, clips: &[Clip], bounds: Rect, scale: f64) -> Option<()> {
    cr.scale(scale, scale);
    cr.translate(-f64::from(bounds.left), -f64::from(bounds.top));
    for clip in clips {
        cr.save().ok()?;
        match clip {
            Clip::Ink { points, style } => {
                let [r, g, b, a] = style.rgba.map(|c| f64::from(c) / 255.0);
                cr.set_source_rgba(r, g, b, a);
                cr.set_line_width(f64::from(style.width));
                cr.set_line_cap(cairo::LineCap::Round);
                cr.set_line_join(cairo::LineJoin::Round);
                if style.multiply {
                    cr.set_operator(cairo::Operator::Multiply);
                }
                for &(x, y) in points {
                    cr.line_to(f64::from(x), f64::from(y));
                }
                cr.stroke().ok()?;
            }
            // Set as the file sets it (`Objects::put_text`), in the face fontconfig gives for
            // Helvetica.
            Clip::Text(typed) => {
                let size = f64::from(typed.style.size);
                let [r, g, b] = typed.style.rgb.map(|c| f64::from(c) / 255.0);
                cr.set_source_rgb(r, g, b);
                cr.select_font_face(
                    "Helvetica",
                    cairo::FontSlant::Normal,
                    cairo::FontWeight::Normal,
                );
                cr.set_font_size(size);
                let (x, y) = (f64::from(typed.at.0), f64::from(typed.at.1));
                let pad = f64::from(PADDING) * size;
                for (i, line) in typed.text.split('\n').enumerate() {
                    let down = f64::from(BASELINE) + i as f64 * f64::from(LEADING);
                    cr.move_to(x + pad, y + pad + down * size);
                    cr.show_text(line).ok()?;
                }
            }
            Clip::Image { place, picture } => {
                let [a, b, c, d, e, f] = place.map(f64::from);
                cr.transform(cairo::Matrix::new(a, b, c, d, e, f));
                // An SVG as vectors, from its source.
                if picture.svg {
                    let handle = librsvg_rebind::Handle::from_data(&picture.data).ok()?;
                    let unit = librsvg_rebind::Rectangle::new(0.0, 0.0, 1.0, 1.0);
                    handle.render_document(cr, &unit).ok()?;
                    cr.restore().ok()?;
                    continue;
                }
                let image = surface_of(picture)?;
                cr.scale(
                    1.0 / f64::from(picture.width),
                    1.0 / f64::from(picture.height),
                );
                cr.set_source_surface(&image, 0.0, 0.0).ok()?;
                cr.paint().ok()?;
            }
        }
        cr.restore().ok()?;
    }
    Some(())
}

/// `picture`'s pixels as cairo holds them, premultiplied: a JPEG decoded by GDK, and handed to
/// an SVG as it is.
fn surface_of(picture: &Picture) -> Option<cairo::ImageSurface> {
    let rgba = match picture.jpeg {
        true => {
            let texture = gdk::Texture::from_bytes(&glib::Bytes::from(&picture.data)).ok()?;
            crate::look::pixels(&texture)?.data
        }
        false => picture.rgba()?,
    };
    let (w, h) = (picture.width, picture.height);
    let stride = cairo::Format::ARgb32.stride_for_width(w).ok()?;
    let mut data = vec![0u8; stride as usize * h as usize];
    let rows = data.chunks_exact_mut(stride as usize);
    for (row, from) in rows.zip(rgba.chunks_exact(w as usize * 4)) {
        let pixels = row.as_chunks_mut::<4>().0.iter_mut();
        for (to, &[r, g, b, a]) in pixels.zip(from.as_chunks::<4>().0) {
            let times = |c: u8| ((u16::from(c) * u16::from(a) + 127) / 255) as u8;
            *to = u32::from_be_bytes([a, times(r), times(g), times(b)]).to_ne_bytes();
        }
    }
    let surface = cairo::ImageSurface::create_for_data(
        data,
        cairo::Format::ARgb32,
        w as i32,
        h as i32,
        stride,
    )
    .ok()?;
    if picture.jpeg {
        surface
            .set_mime_data("image/jpeg", picture.data.clone())
            .ok()?;
    }
    Some(surface)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A copy's PNG has no alpha where every pixel is opaque, keeps it where one is not, and reads
    /// back as cairo drew it either way.
    #[test]
    fn a_png_keeps_alpha_only_where_a_pixel_is_clear() {
        // cairo's premultiplied pixels in memory, B, G, R, A: red, and blue at half alpha.
        let (red, blue) = ([0, 0, 255, 255], [128, 0, 0, 128]);
        for (pixels, alpha) in [([red, red], false), ([red, blue], true)] {
            let png = encoded(pixels.as_flattened(), 2, 1, 8).unwrap();
            // The IHDR's colour type: 2 for RGB, 6 for RGBA.
            assert_eq!(png[25], if alpha { 6 } else { 2 });
            let back = gdk::Texture::from_bytes(&glib::Bytes::from(&png)).unwrap();
            let mut straight = gdk::TextureDownloader::new(&back);
            straight.set_format(gdk::MemoryFormat::R8g8b8a8);
            let (bytes, _) = straight.download_bytes();
            let want: &[u8] = match alpha {
                true => &[255, 0, 0, 255, 0, 0, 255, 128],
                false => &[255, 0, 0, 255, 255, 0, 0, 255],
            };
            assert_eq!(&bytes[..8], want);
        }
    }
}
