use crate::desktop_file::DesktopFiles;
use crate::gtk_helpers::{IronbarGlibExt, IronbarPaintableExt};
use crate::{rc_mut, spawn};
use color_eyre::{Help, Report, Result};
use glib::Bytes;
use gtk::gdk::{Paintable, Texture};
use gtk::gdk_pixbuf::Pixbuf;
use gtk::prelude::*;
use gtk::{IconLookupFlags, IconPaintable, IconTheme, Picture, TextDirection};
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use tracing::{debug, warn};

fn lookup_icon(theme: &IconTheme, name: &str, size: i32, scale: i32) -> IconPaintable {
    theme.lookup_icon(
        name,
        &[],
        size,
        scale,
        TextDirection::None,
        IconLookupFlags::empty(),
    )
}

#[derive(Debug, Clone, Eq, Hash, PartialEq)]
struct ImageRef {
    size: i32,
    location: Option<ImageLocation>,
    theme: IconTheme,
}

impl ImageRef {
    fn new(size: i32, location: Option<ImageLocation>, theme: IconTheme) -> Self {
        Self {
            size,
            location,
            theme,
        }
    }
}

#[derive(Debug, Clone, Eq, Hash, PartialEq)]
enum ImageLocation {
    Icon(String),
    Local(PathBuf),
    Steam(String),
    #[cfg(feature = "http")]
    Remote(reqwest::Url),
}

#[derive(Debug)]
struct Cache {
    location_cache: HashMap<(Box<str>, i32), ImageRef>,
    paintable_cache: HashMap<ImageRef, Option<Paintable>>,
}

impl Cache {
    fn new() -> Self {
        Self {
            location_cache: HashMap::new(),
            paintable_cache: HashMap::new(),
        }
    }

    fn clear(&mut self) {
        self.location_cache.clear();
        self.paintable_cache.clear();
    }
}

#[derive(Debug, Clone)]
pub struct Provider {
    desktop_files: DesktopFiles,
    icon_theme: RefCell<Option<IconTheme>>,
    overrides: Rc<RefCell<HashMap<String, String>>>,
    cache: Rc<RefCell<Cache>>,
}

impl Provider {
    pub fn new(desktop_files: DesktopFiles, overrides: &HashMap<String, String>) -> Self {
        let mut overrides_map = HashMap::with_capacity(overrides.len());
        overrides_map.extend(overrides.clone());

        Self {
            desktop_files,
            icon_theme: RefCell::new(None),
            overrides: rc_mut!(overrides_map),
            cache: rc_mut!(Cache::new()),
        }
    }

    /// Attempts to resolve the provided input into a `Pixbuf`,
    /// and load that `Pixbuf` into the provided `Picture` widget.
    ///
    /// If `use_fallback` is `true`, a fallback icon will be used
    /// where an image cannot be found.
    ///
    /// Returns `true` if the image was successfully loaded,
    /// or `false` if the image could not be found.
    /// May also return an error if the resolution or loading process failed.
    pub async fn load_into_picture(
        &self,
        input: &str,
        size: i32,
        use_fallback: bool,
        picture: &Picture,
    ) -> Result<bool> {
        let image_ref = self.get_ref(input, size).await?;
        debug!("image ref for {input}: {:?}", image_ref);

        let paintable = if let Some(pixbuf) = self.cache.borrow().paintable_cache.get(&image_ref) {
            pixbuf.clone()
        } else {
            let pixbuf =
                Self::get_paintable(&image_ref, picture.scale_factor(), use_fallback).await?;

            self.cache
                .borrow_mut()
                .paintable_cache
                .insert(image_ref, pixbuf.clone());

            pixbuf
        };

        let has_match = paintable.is_some();
        picture.set_paintable(paintable.as_ref());

        Ok(has_match)
    }

    /// Like [`Provider::load_into_picture`], but does not return an error if the image could not be found.
    ///
    /// If an image is not resolved, a warning is logged. Errors are also logged.
    pub async fn load_into_picture_silent(
        &self,
        input: &str,
        size: i32,
        use_fallback: bool,
        picture: &Picture,
    ) {
        match self
            .load_into_picture(input, size, use_fallback, picture)
            .await
        {
            Ok(true) => {}
            Ok(false) => warn!("failed to resolve image: {input}"),
            Err(e) => warn!("failed to load image: {input}: {e:?}"),
        }
    }

    /// Returns the `ImageRef` for the provided input.
    ///
    /// This contains the location of the image if it can be resolved.
    /// The ref will be loaded from cache if present.
    async fn get_ref(&self, input: &str, size: i32) -> Result<ImageRef> {
        let key = (input.into(), size);

        if let Some(location) = self.cache.borrow().location_cache.get(&key) {
            Ok(location.clone())
        } else {
            let location = self.resolve_location(input, size, 0).await?;
            let image_ref = ImageRef::new(size, location, self.icon_theme());

            self.cache
                .borrow_mut()
                .location_cache
                .insert(key, image_ref.clone());
            Ok(image_ref)
        }
    }

    /// Attempts to resolve the provided input into an `ImageLocation`.
    ///
    /// This will resolve all of:
    /// - The current icon theme
    /// - The file on disk
    /// - Steam icons
    /// - Desktop files (`Icon` keys)
    /// - HTTP(S) URLs
    async fn resolve_location(
        &self,
        input: &str,
        size: i32,
        recurse_depth: u8,
    ) -> Result<Option<ImageLocation>> {
        const MAX_RECURSE_DEPTH: u8 = 2;

        let input_override = self.overrides.borrow().get(input).cloned();
        let input = input_override.as_deref().unwrap_or(input);

        let should_parse_desktop_file = !Self::is_explicit_input(input);

        let (input_type, input_name) = input
            .split_once(':')
            .map_or((None, input), |(t, n)| (Some(t), n));

        let location = match input_type {
            Some(_t @ "icon") => Some(ImageLocation::Icon(input_name.to_string())),
            Some(_t @ "file") => Some(ImageLocation::Local(PathBuf::from(
                input_name[2..].to_string(),
            ))),
            #[cfg(feature = "http")]
            Some(_t @ ("http" | "https")) => input.parse().ok().map(ImageLocation::Remote),
            None if input_name.starts_with("steam_app_") => Some(ImageLocation::Steam(
                input_name.chars().skip("steam_app_".len()).collect(),
            )),
            None if self.icon_theme().has_icon(input_name) => {
                Some(ImageLocation::Icon(input_name.to_string()))
            }
            Some(input_type) => {
                warn!(
                    "{:?}",
                    Report::msg(format!("Unsupported image type: {input_type}"))
                        .note("You may need to recompile with support if available")
                );
                None
            }
            None if PathBuf::from(input_name).is_file() => {
                Some(ImageLocation::Local(PathBuf::from(input_name)))
            }
            None if recurse_depth == MAX_RECURSE_DEPTH => None,
            None if should_parse_desktop_file => {
                let location = self
                    .desktop_files
                    .find(input_name)
                    .await?
                    .and_then(|input| input.icon);

                if let Some(location) = location {
                    if location == input_name {
                        None
                    } else {
                        Box::pin(self.resolve_location(&location, size, recurse_depth + 1)).await?
                    }
                } else {
                    None
                }
            }
            None => None,
        };

        Ok(location)
    }

    /// Attempts to load the provided `ImageRef` into a `Pixbuf`.
    ///
    /// If `use_fallback` is `true`, a fallback icon will be used
    /// where an image cannot be found.
    async fn get_paintable(
        image_ref: &ImageRef,
        scale: i32,
        use_fallback: bool,
    ) -> Result<Option<Paintable>> {
        const FALLBACK_ICON_NAME: &str = "dialog-question-symbolic";

        let buf = match &image_ref.location {
            Some(ImageLocation::Icon(name)) => Ok(Some(
                lookup_icon(&image_ref.theme, name, image_ref.size, scale).upcast::<Paintable>(),
            )),
            Some(ImageLocation::Local(path)) if path.extension().unwrap_or_default() == "svg" => {
                let scaled_size = image_ref.size * scale;

                let pixbuf = Pixbuf::from_file_at_scale(path, scaled_size, scaled_size, true)?;

                let buffer = pixbuf.save_to_bufferv("png", &[])?;
                let bytes = Bytes::from_owned(buffer);

                let texture = Texture::from_bytes(&bytes)?;
                Ok(Some(texture.upcast::<Paintable>()))
            }
            Some(ImageLocation::Local(path)) => Texture::from_filename(path)
                .map(|t| t.scale(image_ref.size as f64, image_ref.size as f64)),
            Some(ImageLocation::Steam(app_id)) => {
                const SIZES: [i32; 8] = [16, 24, 32, 48, 64, 96, 128, 256];
                let size = SIZES
                    .into_iter()
                    .find(|&s| s >= image_ref.size)
                    .or_else(|| SIZES.into_iter().rfind(|&s| s < image_ref.size))
                    .unwrap_or(*SIZES.first().expect("sizes should have length > 0"));

                let path = dirs::data_dir().map_or_else(
                    || Err(Report::msg("Missing XDG data dir")),
                    |dir| {
                        Ok(dir.join(format!(
                            "icons/hicolor/{size}x{size}/apps/steam_icon_{app_id}.png"
                        )))
                    },
                )?;

                Texture::from_filename(path)
                    .map(|t| t.scale(image_ref.size as f64, image_ref.size as f64))
            }
            #[cfg(feature = "http")]
            Some(ImageLocation::Remote(uri)) => {
                warn!(
                    "remote image fetching is DEPRECATED and will be removed in a future release"
                );
                let (tx, rx) = tokio::sync::oneshot::channel();
                let uri = uri.clone();
                spawn(async move {
                    let res = async {
                        let res = reqwest::get(uri).await?;
                        if res.status().is_success() {
                            Ok(res.bytes().await?)
                        } else {
                            Err(Report::msg(format!(
                                "error fetching remote image: HTTP {}",
                                res.status()
                            )))
                        }
                    }
                    .await;
                    let _ = tx.send(res);
                });
                let bytes = rx
                    .await
                    .map_err(|_| Report::msg("HTTP fetch cancelled"))??;
                Texture::from_bytes(&Bytes::from_owned(bytes))
                    .map(|t| t.scale(image_ref.size as f64, image_ref.size as f64))
            }
            None if use_fallback => {
                warn!("failed to resolve {:?}, using fallback", image_ref.location);
                Ok(Some(
                    lookup_icon(&image_ref.theme, FALLBACK_ICON_NAME, image_ref.size, scale)
                        .upcast::<Paintable>(),
                ))
            }
            None => Ok(None),
        }?;

        if let Some(buf) = &buf {
            buf.set_tag("image-location", format!("{:?}", image_ref.location));
            buf.set_tag("image-size", image_ref.size);
            buf.set_tag("image-scale", scale);
            buf.set_tag("use-fallback", use_fallback);
        }

        Ok(buf)
    }

    /// Returns true if the input starts with a prefix
    /// that is supported by the parser
    /// (i.e. the parser would not fall back to checking the input).
    pub fn is_explicit_input(input: &str) -> bool {
        input.starts_with("icon:")
            || input.starts_with("file://")
            || input.starts_with("http://")
            || input.starts_with("https://")
            || input.starts_with('/')
    }

    pub fn icon_theme(&self) -> IconTheme {
        self.icon_theme
            .borrow()
            .clone()
            .expect("theme should be set on bar init")
    }

    /// Looks up an icon from the configured icon theme.
    pub fn lookup_icon(&self, name: &str, size: i32, scale: i32) -> IconPaintable {
        lookup_icon(&self.icon_theme(), name, size, scale)
    }

    /// Sets the custom icon theme name.
    /// If no name is provided, the system default is used.
    pub fn set_icon_theme(&self, theme: Option<&str>) {
        debug!("Setting icon theme to {:?}", theme);

        let icon_theme = self
            .icon_theme
            .borrow_mut()
            .get_or_insert_with(|| {
                let icon_theme = IconTheme::new();
                icon_theme.set_display(Some(&crate::get_display()));
                icon_theme
            })
            .clone();

        // `None` resets `custom_theme`, so the theme follows `gtk-icon-theme-name` again
        icon_theme.set_theme_name(theme);
        self.cache.borrow_mut().clear();

        *self.icon_theme.borrow_mut() = Some(icon_theme);
        self.cache.borrow_mut().clear();
    }

    pub fn set_overrides(&self, overrides: &HashMap<String, String>) {
        let mut overrides_map = HashMap::with_capacity(overrides.len());
        overrides_map.extend(overrides.clone());

        self.overrides.replace(overrides_map);

        self.cache.borrow_mut().clear();
    }
}
