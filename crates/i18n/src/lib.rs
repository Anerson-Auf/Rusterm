use std::sync::atomic::{AtomicU8, Ordering};

mod messages;
pub use messages::*;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Language {
    English,
    Russian,
}

// The application has one UI language. Session workers also produce messages.
static ACTIVE: AtomicU8 = AtomicU8::new(Language::Russian as u8);

impl Language {
    pub fn current() -> Self {
        match ACTIVE.load(Ordering::Relaxed) {
            n if n == Self::Russian as u8 => Self::Russian,
            _ => Self::English,
        }
    }

    pub fn activate(self) {
        ACTIVE.store(self as u8, Ordering::Relaxed);
    }

    pub const fn code(self) -> &'static str {
        match self {
            Self::English => "en",
            Self::Russian => "ru",
        }
    }

    fn from_tag(tag: &str) -> Option<Self> {
        let code = tag.split(['-', '_', '.', '@']).next()?;
        [Self::English, Self::Russian]
            .into_iter()
            .find(|lang| lang.code().eq_ignore_ascii_case(code))
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Preference {
    #[default]
    System,
    Fixed(Language),
}

impl Preference {
    pub fn parse(value: &str) -> Self {
        match value.trim() {
            "ru" => Self::Fixed(Language::Russian),
            "en" => Self::Fixed(Language::English),
            _ => Self::System,
        }
    }

    pub const fn code(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Fixed(lang) => lang.code(),
        }
    }

    pub fn resolve(self) -> Language {
        self.resolve_from(sys_locale::get_locales())
    }

    fn resolve_from(self, mut tags: impl Iterator<Item = String>) -> Language {
        match self {
            Self::Fixed(lang) => lang,
            Self::System => tags
                .find_map(|tag| Language::from_tag(&tag))
                .unwrap_or(Language::English),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Language::*,
        Preference::{self, *},
    };

    #[test]
    fn follows_the_first_supported_locale_unless_overridden() {
        let tags = || {
            ["fr-CA", "RU_ru.UTF-8", "en-US"]
                .into_iter()
                .map(String::from)
        };
        assert_eq!(System.resolve_from(tags()), Russian);
        assert_eq!(Fixed(English).resolve_from(tags()), English);
        assert_eq!(System.resolve_from(std::iter::empty()), English);
        assert_eq!(System.resolve_from(["russian".into()].into_iter()), English);
        for preference in [System, Fixed(English), Fixed(Russian)] {
            assert_eq!(Preference::parse(preference.code()), preference);
        }
        assert_eq!(Preference::parse("corrupt"), System);
    }
}
