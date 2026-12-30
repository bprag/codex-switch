use gpui::{AssetSource, SharedString};
use std::borrow::Cow;

pub struct Assets;
impl AssetSource for Assets {
    fn load(&self, path: &str) -> anyhow::Result<Option<Cow<'static, [u8]>>> {
        let d = match path {
            "switch" => {
                return Ok(Some(Cow::Borrowed(include_bytes!(
                    "../../assets/icons/status.svg"
                ))));
            }
            "user" => "M3 21a9 8 0 0 1 18 0M16 7a4 4 0 1 1-8 0 4 4 0 1 1 8 0",
            "sun" => {
                "M16 12a4 4 0 1 1-8 0 4 4 0 1 1 8 0M12 2v2M12 20v2M2 12h2M20 12h2M5 5l1.5 1.5M17.5 17.5 19 19M5 19l1.5-1.5M17.5 6.5 19 5"
            }
            "moon" => "M20.8 13.4A9 9 0 0 1 10.6 3.2 9 9 0 1 0 20.8 13.4Z",
            "monitor" => "M4 3h16q2 0 2 2v10q0 2-2 2H4q-2 0-2-2V5q0-2 2-2ZM12 17v4M8 21h8",
            "swap" => "M3 7h18l-4-4M21 17H3l4 4",
            "plus" => "M5 12h14M12 5v14",
            "search" => "M17 10a7 7 0 1 1-14 0 7 7 0 1 1 14 0M15.5 15.5 21 21",
            "more" => "M4 12h.1M12 12h.1M20 12h.1",
            "loader" => "M21 12a9 9 0 1 1-9-9",
            "refresh" => "M20 4v6h-6M4 20v-6h6M5 9a8 8 0 0 1 15 1M19 15a8 8 0 0 1-15-1",
            "back" => "M21 12H3l7-7m-7 7 7 7",
            "info" => "M21 12a9 9 0 1 1-18 0 9 9 0 1 1 18 0M12 11v5M12 7.5v.3",
            "x" => "M6 6l12 12M18 6 6 18",
            _ => return Ok(None),
        };
        let stroke = if path == "more" { 3.5 } else { 1.8 };
        let svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24"><path d="{d}" fill="none" stroke="black" stroke-width="{stroke}" stroke-linejoin="round" stroke-linecap="round"/></svg>"#
        );
        Ok(Some(Cow::Owned(svg.into_bytes())))
    }
    fn list(&self, _: &str) -> anyhow::Result<Vec<SharedString>> {
        Ok(Vec::new())
    }
}
