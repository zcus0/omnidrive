//! What a file is, from its extension alone.
//!
//! Deliberately a static table: reading the first bytes of every file to guess a
//! MIME type would mean downloading them, which an analyzer must never do.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Category {
    Video,
    Audio,
    Image,
    Document,
    Archive,
    Code,
    Other,
}

impl Category {
    pub const ALL: [Category; 7] = [
        Category::Video,
        Category::Audio,
        Category::Image,
        Category::Document,
        Category::Archive,
        Category::Code,
        Category::Other,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Category::Video => "Video",
            Category::Audio => "Audio",
            Category::Image => "Images",
            Category::Document => "Documents",
            Category::Archive => "Archives",
            Category::Code => "Code",
            Category::Other => "Other",
        }
    }

    /// A representative extension, so the UI can colour a row consistently.
    pub fn sample_ext(self) -> &'static str {
        match self {
            Category::Video => "mkv",
            Category::Audio => "flac",
            Category::Image => "jpg",
            Category::Document => "pdf",
            Category::Archive => "zip",
            Category::Code => "rs",
            Category::Other => "",
        }
    }

    /// Classify by extension, case-insensitively.
    pub fn of_extension(ext: &str) -> Category {
        let e = ext.trim_start_matches('.').to_ascii_lowercase();
        match e.as_str() {
            "mkv" | "mp4" | "avi" | "mov" | "webm" | "m4v" | "wmv" | "flv" | "mpg" | "mpeg"
            | "ts" | "m2ts" | "vob" | "3gp" | "ogv" => Category::Video,
            "mp3" | "flac" | "wav" | "aac" | "ogg" | "m4a" | "opus" | "wma" | "aiff" | "alac"
            | "ape" => Category::Audio,
            "jpg" | "jpeg" | "png" | "gif" | "webp" | "heic" | "heif" | "raw" | "bmp" | "svg"
            | "tif" | "tiff" | "cr2" | "nef" | "arw" | "dng" | "psd" | "avif" => Category::Image,
            "pdf" | "doc" | "docx" | "txt" | "md" | "odt" | "rtf" | "xls" | "xlsx" | "ods"
            | "ppt" | "pptx" | "odp" | "csv" | "epub" | "mobi" => Category::Document,
            "zip" | "rar" | "7z" | "tar" | "gz" | "bz2" | "xz" | "zst" | "tgz" | "tbz" | "iso"
            | "dmg" | "cab" => Category::Archive,
            "rs" | "tsx" | "js" | "jsx" | "py" | "go" | "c" | "h" | "cpp" | "hpp"
            | "java" | "kt" | "swift" | "sh" | "bash" | "ps1" | "toml" | "json" | "yaml"
            | "yml" | "xml" | "sql" | "html" | "css" | "scss" | "lua" | "rb" | "php" | "dart"
            | "lock" | "ini" | "conf" => Category::Code,
            _ => Category::Other,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extensions_map_to_categories() {
        assert_eq!(Category::of_extension("MKV"), Category::Video);
        assert_eq!(Category::of_extension(".mp3"), Category::Audio);
        assert_eq!(Category::of_extension("jpg"), Category::Image);
        assert_eq!(Category::of_extension("pdf"), Category::Document);
        assert_eq!(Category::of_extension("7z"), Category::Archive);
        assert_eq!(Category::of_extension("rs"), Category::Code);
        assert_eq!(Category::of_extension(""), Category::Other);
        assert_eq!(Category::of_extension("qqq"), Category::Other);
    }

    #[test]
    fn every_category_has_a_label_and_a_sample() {
        for c in Category::ALL {
            assert!(!c.label().is_empty());
            // The sample extension must classify back to its own category.
            if c != Category::Other {
                assert_eq!(Category::of_extension(c.sample_ext()), c, "{c:?}");
            }
        }
    }

    #[test]
    fn an_extension_list_is_complete() {
        // Spot-check that no common video extension fell into "Other".
        for e in ["mp4", "mkv", "avi", "mov", "webm"] {
            assert_eq!(Category::of_extension(e), Category::Video, "{e}");
        }
    }
}
