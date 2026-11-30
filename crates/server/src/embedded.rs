//! What the binary carries, so a deploy is one file: the UI build, the agent binaries, the
//! config files (all listed by `build.rs`) and the root HTML template.

#![allow(missing_docs)] // generated statics, documented here

include!(concat!(env!("OUT_DIR"), "/embedded.rs"));

/// The HTML shell for first visits.
pub static ROOT_TEMPLATE: &str = include_str!("../../../resources/views/app.html");

/// The embedded file at `path` (relative to `public/`, e.g. `build/assets/app.js`).
pub fn file(path: &str) -> Option<&'static [u8]> {
    FILES.iter().find(|(p, _)| *p == path).map(|(_, bytes)| *bytes)
}

/// The Vite manifest, if the UI was built before the panel.
pub fn manifest() -> Option<&'static [u8]> {
    file("build/.vite/manifest.json")
}

/// `Content-Type` by extension, for what `public/` holds.
pub fn content_type(path: &str) -> &'static str {
    match path.rsplit('.').next().unwrap_or_default() {
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" | "map" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        "txt" | "sha256" => "text/plain; charset=utf-8",
        "html" => "text/html; charset=utf-8",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn content_types() {
        assert_eq!(super::content_type("build/assets/app-1a.js"), "text/javascript; charset=utf-8");
        assert_eq!(super::content_type("agent/linux-amd64/intf-agent"), "application/octet-stream");
        assert_eq!(super::content_type("agent/linux-amd64/intf-agent.sha256"), "text/plain; charset=utf-8");
        assert!(super::ROOT_TEMPLATE.contains("{{ inertia }}"));
        assert!(super::CONFIG.iter().any(|(name, _)| *name == "default"), "config/default.toml is embedded");
    }
}
