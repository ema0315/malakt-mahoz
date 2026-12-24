use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

use gpui_kit::*;
use malakt_ai::shell::Shell;
use malakt_ai::tools;
use malakt_core::folders::{self, Home};

pub type Homes = Arc<Mutex<Vec<Home>>>;

struct Known {
    here: Home,
    wsl: BTreeMap<String, Home>,
    shared: Homes,
}

impl Global for Known {}

pub fn connect(here: Option<Home>, cx: &mut App) {
    let Some(here) = here else {
        return;
    };
    cx.set_global(Known {
        shared: Arc::new(Mutex::new(vec![here.clone()])),
        here,
        wsl: BTreeMap::new(),
    });
    refresh(cx);
}

pub fn homes(cx: &App) -> Homes {
    let known = cx.try_global::<Known>();
    known.map(|known| known.shared.clone()).unwrap_or_default()
}

fn distros(cx: &App) -> Vec<String> {
    let used = [
        crate::term::ai_shell(cx),
        crate::term::command_shell(cx).0,
        crate::ai::shared(cx).read(cx).agent_shell(cx),
    ];
    let mut names: Vec<String> = used
        .into_iter()
        .filter_map(|shell| match shell {
            Shell::Wsl { distro } => Some(distro),
            _ => None,
        })
        .collect();
    names.sort();
    names.dedup();
    names
}

pub fn reread(cx: &mut App) -> Option<Task<()>> {
    let known = cx.try_global::<Known>()?;
    let (here, mut wsl) = (known.here.clone(), known.wsl.clone());
    let used = distros(cx);
    let read = cx.background_executor().spawn(async move {
        let mut homes = vec![here];
        for distro in used {
            if !wsl.contains_key(&distro) {
                if let Some(home) = tools::wsl_skill_home(&distro) {
                    wsl.insert(distro.clone(), home);
                }
            }
            homes.extend(wsl.get(&distro).cloned());
        }
        (folders::read(&homes), homes, wsl)
    });
    Some(cx.spawn(async move |cx| {
        let (found, homes, wsl) = read.await;
        cx.update(|cx| {
            let known = cx.global_mut::<Known>();
            known.wsl = wsl;
            *known.shared.lock().unwrap_or_else(PoisonError::into_inner) = homes;
            crate::db::shared(cx).update(cx, |db, cx| {
                if db.store.put_folder_skills(found) {
                    cx.notify();
                }
            });
        });
    }))
}

pub fn refresh(cx: &mut App) {
    if let Some(reading) = reread(cx) {
        reading.detach();
    }
}
