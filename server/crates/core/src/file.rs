use std::fmt;

use serde::{Deserialize, Serialize};

use crate::{FILE_LIMIT_BYTES, NameError};

const NAME_LIMIT: usize = 200;
const EXTENSION_LIMIT: usize = 10;
const MD5_LETTERS: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileKind {
    Image,
    Video,
    Model,
    Document,
    Code,
    Other,
}

impl fmt::Display for FileKind {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Image => "图片",
            Self::Video => "视频",
            Self::Model => "模型",
            Self::Document => "文档",
            Self::Code => "代码",
            Self::Other => "其他文件",
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct FileName(String);

impl TryFrom<String> for FileName {
    type Error = NameError;

    fn try_from(text: String) -> Result<Self, NameError> {
        Self::parse(&text)
    }
}

impl From<FileName> for String {
    fn from(name: FileName) -> Self {
        name.0
    }
}

impl FileName {
    pub fn parse(text: &str) -> Result<Self, NameError> {
        let odd = |letter: char| letter.is_control() || matches!(letter, '/' | '\\' | '"');
        let usable = (1..=NAME_LIMIT).contains(&text.len())
            && text.trim() == text
            && !text.starts_with('.')
            && !text.contains(odd);
        if usable { Ok(Self(text.to_owned())) } else { Err(NameError::File) }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn extension(&self) -> Option<String> {
        let (_, end) = self.0.rsplit_once('.')?;
        let plain = (1..=EXTENSION_LIMIT).contains(&end.len())
            && end.bytes().all(|byte| byte.is_ascii_alphanumeric());
        plain.then(|| end.to_ascii_lowercase())
    }

    pub fn kind(&self) -> FileKind {
        match self.extension().as_deref().unwrap_or_default() {
            "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "avif" => FileKind::Image,
            "mp4" | "webm" | "mov" => FileKind::Video,
            "glb" | "gltf" | "fbx" | "obj" | "stl" | "usdz" | "blend" => FileKind::Model,
            "md" | "txt" | "pdf" | "html" | "csv" | "docx" | "xlsx" | "pptx" => FileKind::Document,
            _ => FileKind::Other,
        }
    }
}

impl fmt::Display for FileName {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Md5([u8; 16]);

impl TryFrom<String> for Md5 {
    type Error = NameError;

    fn try_from(text: String) -> Result<Self, NameError> {
        Self::parse(&text)
    }
}

impl From<Md5> for String {
    fn from(md5: Md5) -> Self {
        md5.to_string()
    }
}

impl Md5 {
    pub fn parse(text: &str) -> Result<Self, NameError> {
        if text.len() != MD5_LETTERS || !text.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(NameError::Md5);
        }
        let mut bytes = [0; 16];
        for (byte, pair) in bytes.iter_mut().zip(text.as_bytes().chunks(2)) {
            let pair = std::str::from_utf8(pair).map_err(|_| NameError::Md5)?;
            *byte = u8::from_str_radix(pair, 16).map_err(|_| NameError::Md5)?;
        }
        Ok(Self(bytes))
    }

    pub fn bytes(&self) -> &[u8] {
        &self.0
    }
}

impl fmt::Display for Md5 {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|byte| write!(formatter, "{byte:02x}"))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Offer {
    pub name: FileName,
    pub bytes: u64,
    pub md5: Md5,
}

impl Offer {
    pub fn is_sized(&self) -> bool {
        (1..=FILE_LIMIT_BYTES).contains(&self.bytes)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct File {
    pub number: u32,
    pub offer: Offer,
    pub stored: bool,
}

#[cfg(test)]
mod tests {
    use super::{FileKind, FileName, Md5};

    #[test]
    fn file_names_stay_inside_one_folder() {
        for good in ["正面.png", "a b.md", "模型.v2.glb", "README"] {
            assert!(FileName::parse(good).is_ok(), "{good}");
        }
        for bad in ["", ".env", "a/b.png", "a\\b.png", "a\nb", "a\"b", " a", "a ", &"长".repeat(67)] {
            assert!(FileName::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn kinds_follow_the_extension() {
        let kind = |name: &str| FileName::parse(name).unwrap().kind();
        assert_eq!(kind("正面.PNG"), FileKind::Image);
        assert_eq!(kind("转一圈.mp4"), FileKind::Video);
        assert_eq!(kind("灯.v2.glb"), FileKind::Model);
        assert_eq!(kind("说明.md"), FileKind::Document);
        assert_eq!(kind("README"), FileKind::Other);
        assert_eq!(kind("a.看"), FileKind::Other);
    }

    #[test]
    fn checksums_are_plain_hex() {
        let text = "d41d8cd98f00b204e9800998ecf8427e";
        assert_eq!(Md5::parse(&text.to_uppercase()).unwrap().to_string(), text);
        for bad in ["", "d41d", &"g".repeat(32), &format!("{text}0"), "1B2M2Y8AsgTpgAmY7PhCfg=="] {
            assert!(Md5::parse(bad).is_err(), "{bad}");
        }
    }
}
