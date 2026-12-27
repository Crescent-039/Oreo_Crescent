//! Desktop launch choices shared by Slint and the isolated process boundary.
//! Scripted screenshots and measurements use their own validated dimensions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(try_from = "[u32; 2]")]
pub struct LaunchSize([u32; 2]);

impl LaunchSize {
    const FULL_HD: Self = Self([1920, 1080]);
    pub const CHOICES: [Self; 8] = [
        Self([1024, 768]),
        Self([1280, 720]),
        Self([1366, 768]),
        Self([1600, 900]),
        Self::FULL_HD,
        Self([1920, 1200]),
        Self([2560, 1440]),
        Self([3840, 2160]),
    ];

    pub fn pixels(self) -> [u32; 2] {
        self.0
    }
}

impl Default for LaunchSize {
    fn default() -> Self {
        Self::FULL_HD
    }
}

impl TryFrom<[u32; 2]> for LaunchSize {
    type Error = &'static str;

    fn try_from(size: [u32; 2]) -> Result<Self, Self::Error> {
        Self::CHOICES
            .into_iter()
            .find(|choice| choice.0 == size)
            .ok_or("不支持此试玩分辨率，请从列表中选择")
    }
}

/// Desktop presentation is a launch choice, never a map or simulation input.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum LaunchMode {
    #[default]
    Windowed,
    Borderless,
    Exclusive,
}

impl LaunchMode {
    pub fn windowed(&self) -> bool {
        *self == Self::Windowed
    }
}
