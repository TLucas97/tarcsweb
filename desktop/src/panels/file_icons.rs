use gpui::{Image, ImageFormat};
use serde::Deserialize;
use std::{
    collections::HashMap,
    sync::{Arc, OnceLock},
};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Theme {
    file_extensions: HashMap<String, String>,
    file_names: HashMap<String, String>,
    folder_names: HashMap<String, String>,
}

#[derive(Deserialize)]
struct Catalog {
    theme: Theme,
    light: Theme,
    icons: HashMap<String, Icon>,
}

#[derive(Deserialize)]
#[serde(transparent)]
struct Icon {
    svg: String,
    #[serde(skip)]
    image: OnceLock<Arc<Image>>,
}

impl Catalog {
    fn name(&self, name: &str, directory: bool, open: bool, dark: bool) -> String {
        let name = name.to_lowercase();
        let lookup =
            |light: &HashMap<String, String>, normal: &HashMap<String, String>, key: &str| {
                if dark { None } else { light.get(key) }
                    .or_else(|| normal.get(key))
                    .cloned()
            };
        if directory {
            let icon = lookup(&self.light.folder_names, &self.theme.folder_names, &name)
                .unwrap_or_else(|| "folder".to_owned());
            return if !open {
                icon
            } else if let Some(icon) = icon.strip_suffix("_light") {
                format!("{icon}-open_light")
            } else {
                format!("{icon}-open")
            };
        }
        lookup(&self.light.file_names, &self.theme.file_names, &name)
            .or_else(|| {
                name.match_indices('.').find_map(|(dot, _)| {
                    lookup(
                        &self.light.file_extensions,
                        &self.theme.file_extensions,
                        &name[dot + 1..],
                    )
                })
            })
            .unwrap_or_else(|| "file".to_owned())
    }
}

pub(crate) fn image(name: &str, directory: bool, open: bool, dark: bool) -> Option<Arc<Image>> {
    static CATALOG: OnceLock<Catalog> = OnceLock::new();
    let catalog = CATALOG.get_or_init(|| {
        serde_json::from_str(include_str!("file_icons/catalog.json"))
            .expect("valid bundled Material Icon Theme catalog")
    });
    let name = catalog.name(name, directory, open, dark);
    let asset = catalog.icons.get(&name)?;
    Some(
        asset
            .image
            .get_or_init(|| {
                Arc::new(Image::from_bytes(
                    ImageFormat::Svg,
                    asset.svg.as_bytes().to_vec(),
                ))
            })
            .clone(),
    )
}
