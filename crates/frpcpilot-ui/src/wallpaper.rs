use std::hash::{Hash, Hasher};
use std::sync::Arc;

use gpui_kit::component::ActiveTheme as _;
pub(crate) use gpui_kit::component::TITLE_BAR_HEIGHT;
use gpui_kit::*;
use image::{Frame, ImageBuffer, Rgba, imageops};

use crate::theme;

pub(crate) fn title_bar_fill(cx: &App) -> Hsla {
    cx.theme().title_bar.opacity(0.62)
}

pub(crate) fn layer(source: ImageSource, cx: &App) -> Div {
    let original = source.clone();
    let blurred_strip = canvas(
        move |_, window, cx| {
            let image = match source {
                ImageSource::Resource(resource) => {
                    window.use_asset::<ImgResourceLoader>(&resource, cx)?.ok()?
                }
                ImageSource::Image(image) => image.use_render_image(window, cx)?,
                _ => return None,
            };
            let size = image.size(0);
            let blurred = window.use_asset::<BlurredWallpaper>(&WallpaperFrame(image), cx)??;
            Some((blurred, size))
        },
        |bounds, backdrop, window, cx| {
            if let Some((image, source_size)) = backdrop {
                // Use the wallpaper's full cover bounds, then paint only the title bar strip.
                let image_bounds = ObjectFit::Cover.get_bounds(bounds, source_size);
                let strip = Bounds::new(
                    bounds.origin,
                    size(bounds.size.width, bounds.size.height.min(TITLE_BAR_HEIGHT)),
                );
                window.paint_quad(fill(strip, cx.theme().background));
                if let Err(error) =
                    window.paint_image(strip, image_bounds, Corners::default(), image, 0, false)
                {
                    tracing::debug!("Unable to paint the title bar wallpaper: {error}");
                }
            }
        },
    )
    .absolute()
    .inset_0()
    .size_full();

    div()
        .absolute()
        .inset_0()
        .child(img(original).size_full().object_fit(ObjectFit::Cover))
        .child(blurred_strip)
        .child(div().absolute().inset_0().bg(theme::overlay_color(cx)))
}

#[derive(Clone)]
struct WallpaperFrame(Arc<RenderImage>);

impl Hash for WallpaperFrame {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.0.id.hash(state);
    }
}

struct BlurredWallpaper;

impl Asset for BlurredWallpaper {
    type Source = WallpaperFrame;
    type Output = Option<Arc<RenderImage>>;

    fn load(
        source: Self::Source,
        _: &mut App,
    ) -> impl Future<Output = Self::Output> + Send + 'static {
        async move {
            let dimensions = source.0.size(0);
            let width = u32::from(dimensions.width);
            let height = u32::from(dimensions.height);
            let image = ImageBuffer::<Rgba<u8>, _>::from_raw(width, height, source.0.as_bytes(0)?)?;

            // The wallpaper is already BGRA, and the image filters preserve channel order.
            let scale = 384.0 / f64::from(width.max(height).max(384));
            let scaled = |dimension| (f64::from(dimension) * scale).round().max(1.0) as u32;
            let thumbnail = imageops::thumbnail(&image, scaled(width), scaled(height));
            let blurred = imageops::blur(&thumbnail, 4.5);
            Some(Arc::new(RenderImage::new(vec![Frame::new(blurred)])))
        }
    }
}

pub(crate) fn release_custom_image(image: Arc<Image>, window: &mut Window, cx: &mut App) {
    if let Some(decoded) = image.clone().get_render_image(window, cx) {
        cx.remove_asset::<BlurredWallpaper>(&WallpaperFrame(decoded));
    }
    image.remove_asset(cx);
}
