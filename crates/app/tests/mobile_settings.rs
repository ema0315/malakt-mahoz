use malakt_mahoz::{ai_settings::AiRow, state::SettingsPage, theme::Preset};

#[test]
fn desktop_and_mobile_have_the_same_settings_navigation_and_ai_rows() {
    let pages = malakt_mobile::settings_catalog();
    let pages = pages.as_array().unwrap();
    assert_eq!(pages.len(), SettingsPage::ALL.len());
    for (page, entry) in SettingsPage::ALL.into_iter().zip(pages) {
        assert_eq!(entry["name"], page.label());
        let sections = entry["sections"].as_array().unwrap();
        assert_eq!(sections.len(), page.sections().count());
        for (section, group) in page.sections().zip(sections) {
            assert_eq!(group["name"], section.label());
            assert!(!group["rows"].as_array().unwrap().is_empty());
            if page == SettingsPage::Ai {
                let rows = AiRow::ALL
                    .into_iter()
                    .filter(|r| r.group().label() == section.label())
                    .map(|r| r.name())
                    .collect::<Vec<_>>();
                assert_eq!(
                    rows,
                    group["rows"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|v| v["name"].as_str().unwrap())
                        .collect::<Vec<_>>()
                );
            }
        }
    }
    let themes = Preset::recommended();
    assert_eq!(themes.len(), malakt_core::appearance::THEMES.len());
    for (desktop, mobile) in themes.iter().zip(malakt_core::appearance::THEMES) {
        assert_eq!(desktop.name, mobile.name);
        assert_eq!(desktop.clear, mobile.clear);
        assert_eq!(desktop.blur, mobile.blur);
        assert_eq!(
            desktop.scene.bundled(true).is_some(),
            mobile.scene.is_some()
        );
    }
}
