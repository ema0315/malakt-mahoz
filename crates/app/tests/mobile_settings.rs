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
            malakt_mahoz::theme::bundled(&desktop.scene, true).is_some(),
            mobile.scene.is_some()
        );
    }
}

#[test]
fn phones_use_the_desktop_services_groups_and_recommendations() {
    use malakt_ai::provider::{Access, Provider};
    let catalog = malakt_mobile::ai_services();
    let services = catalog.as_array().unwrap();
    for access in Access::ALL {
        let entries = services
            .iter()
            .filter(|v| v["group"] == access.group())
            .collect::<Vec<_>>();
        let desktop = Provider::ALL
            .into_iter()
            .filter(|p| p.access() == access)
            .collect::<Vec<_>>();
        assert!(entries.len() >= desktop.len());
        for (p, row) in desktop.into_iter().zip(entries) {
            assert_eq!(row["id"], p.as_str());
            assert_eq!(row["name"], p.label());
            assert_eq!(row["badge"], access.badge());
            assert_eq!(row["mark"], access.icon());
            assert_eq!(row["tint"], access.tint());
            if p.runs_cli() {
                assert_eq!(row["kind"], "agent");
            } else {
                assert_eq!(row["model"], p.default_model());
                let ids = row["models"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|v| v["id"].as_str().unwrap())
                    .collect::<Vec<_>>();
                assert_eq!(ids, p.recommended::<&str>(&[]));
            }
        }
    }
    let find = |p: Provider| services.iter().find(|v| v["id"] == p.as_str()).unwrap();
    let plan = find(Provider::ChatGpt);
    let api = find(Provider::OpenAi);
    assert_eq!(plan["kind"], "plan");
    assert_eq!(api["kind"], "api");
    assert_ne!(plan["url"], api["url"]);
    assert!(!plan["model"].as_str().unwrap().is_empty());
    assert_eq!(plan["models"][0]["id"], plan["model"]);
}
