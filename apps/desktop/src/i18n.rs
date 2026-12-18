use cpui::{i18n::Translations, Ui};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LanguagePref {
    #[default]
    System,
    EnUs,
    ZhCn,
}

impl LanguagePref {
    pub fn tag(self) -> Option<&'static str> {
        match self {
            Self::System => None,
            Self::EnUs => Some("en-US"),
            Self::ZhCn => Some("zh-CN"),
        }
    }
}

pub fn translations() -> Translations {
    Translations::new()
        .add("en-US", include_str!("locales/en-US/app.ftl"))
        .add("zh-CN", include_str!("locales/zh-CN/app.ftl"))
}

pub fn install_translations() {
    translations().install();
}

pub fn resolve_system_tag() -> &'static str {
    for lang in cpui::preferred_languages() {
        let lower = lang.to_ascii_lowercase();
        if lower.starts_with("zh") {
            return "zh-CN";
        }
        if lower.starts_with("en") {
            return "en-US";
        }
    }
    "en-US"
}

pub fn apply_language(ui: &mut Ui<'_>, pref: LanguagePref) {
    let tag = pref.tag().unwrap_or_else(resolve_system_tag);
    ui.set_language(tag);
}
