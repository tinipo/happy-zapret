use super::*;

pub(super) fn app() -> App {
    let mut a = App::new(false);
    #[cfg(feature = "terminal")]
    {
        a.terminal.enabled = true;
        a.terminal.offline = false;
    }
    a.search = search::Settings {
        width: 2,
        enabled: true,
        auto: false,
    };
    a
}
pub(super) fn running() -> TrayState {
    TrayState {
        running: true,
        verified: true,
        managed: true,
        alt: "ALT12".into(),
        profiles: vec!["general (ALT12)".into(), "general (ALT5)".into()],
        ..Default::default()
    }
}
fn checked(items: &[TrayItem]) -> Vec<usize> {
    let mut ids = Vec::new();
    for item in items {
        if item.checked {
            assert!(!item.enabled);
            ids.push(item.id);
        }
        ids.extend(checked(&item.children));
    }
    ids.sort_unstable();
    ids
}

#[test]
fn tray_highlights_mode_width_and_profile_without_allowing_reselection() {
    let mut a = app();
    let m = a.tray_menu(running());
    assert_eq!(checked(&m.items), [22, 30, 100]);
    assert_eq!(m.selected(101), Some("ALT5"));
    assert_eq!(m.selected(100), None);
    assert_eq!(m.selected(2), Some("проверить связь"));
    for id in [
        1, 3, 4, 5, 6, 8, 9, 10, 11, 12, 13, 14, 17, 18, 19, 21, 23, 31, 32,
    ] {
        assert!(m.selected(id).is_some(), "{id}");
    }
    assert!(m.items.iter().any(|entry| entry.id == 18));
    assert!(!m.items.iter().any(|entry| entry.id == 5));
    a.search.auto = true;
    a.search.width = 4;
    assert_eq!(checked(&a.tray_menu(running()).items), [23, 31, 100]);
    a.search.enabled = false;
    assert_eq!(checked(&a.tray_menu(running()).items), [23, 32, 100]);
}

#[test]
fn tray_groups_have_unique_commands_and_clean_separators() {
    fn visit(items: &[TrayItem], seen: &mut std::collections::BTreeSet<usize>) {
        let mut separator = true;
        for i in items {
            if i.title.is_empty() {
                assert!(!separator);
                assert!(!i.enabled);
            }
            separator = i.title.is_empty();
            if i.id != 0 {
                assert!(seen.insert(i.id));
                assert!(i.id >= 100 || !tray_action(i.id).is_empty());
                assert!(i.children.is_empty());
            } else if !i.children.is_empty() {
                visit(&i.children, seen);
            }
        }
        assert!(!separator);
    }
    let a = app();
    for state in [
        running(),
        TrayState::default(),
        TrayState {
            paused: 5,
            ..running()
        },
    ] {
        visit(&a.tray_menu(state).items, &mut Default::default());
    }
}

#[test]
fn tray_pause_unknown_and_stopped_do_not_advertise_live_operations() {
    let a = app();
    let paused = a.tray_menu(TrayState {
        paused: 5,
        running: false,
        ..running()
    });
    let unknown = a.tray_menu(TrayState {
        verified: false,
        ..running()
    });
    for id in [2, 3, 4, 5, 10, 11, 12, 13, 14, 24, 100, 101] {
        assert!(paused.selected(id).is_none());
        assert!(unknown.selected(id).is_none());
    }
    assert!(paused.selected(7).is_some());
    assert!(unknown.selected(7).is_none());
    let idle = a.tray_menu(TrayState {
        verified: true,
        ..Default::default()
    });
    assert!(idle
        .selected(if cfg!(feature = "terminal") { 24 } else { 7 })
        .is_some());
    assert!(idle.selected(2).is_none());
    assert!(idle.selected(14).is_none());
    assert!(a
        .tray_menu(TrayState {
            managed: false,
            ..running()
        })
        .selected(14)
        .is_none());
}

#[test]
fn tray_rejects_reordered_removed_replaced_or_paused_profiles() {
    let a = app();
    let m = a.tray_menu(running());
    assert!(m.still_valid(101, &m));
    let mut changed = running();
    changed.profiles[1] = "general (ALT3)".into();
    assert!(!m.still_valid(101, &a.tray_menu(changed)));
    let mut removed = running();
    removed.profiles.pop();
    assert!(!m.still_valid(101, &a.tray_menu(removed)));
    let mut moved = running();
    moved.profiles.reverse();
    assert!(!m.still_valid(101, &a.tray_menu(moved)));
    assert!(!m.still_valid(
        101,
        &a.tray_menu(TrayState {
            paused: 15,
            ..running()
        })
    ));
    let changed = a.tray_menu(TrayState {
        alt: "ALT1".into(),
        ..running()
    });
    assert!(!m.still_valid(2, &changed));
    assert!(!m.still_valid(101, &changed));
    let mut other = a.tray_menu(running());
    other.root.push("different");
    assert!(!m.still_valid(101, &other));
}

#[test]
fn tray_cancel_only_targets_the_original_job() {
    let mut a = app();
    a.job = "watch".into();
    a.work = Some(thread::spawn(|| Ok(())));
    let m = a.tray_menu(running());
    assert_eq!(m.selected(20), Some("отменить фоновую проверку"));
    assert_eq!(a.tray_choice(&m, 20).as_deref(), Some("cancel"));
    assert!(m.selected(9).is_none());
    assert!(m.selected(101).is_none());
    a.operation_started += ms(1);
    assert!(a.tray_choice(&m, 20).is_none());
    a.work.take().unwrap().join().unwrap().unwrap();
    assert!(a.tray_choice(&m, 20).is_none());
}

#[test]
fn tray_dismissal_preserves_window_and_dialog_state() {
    let mut a = app();
    a.visible = false;
    a.page = Settings;
    #[cfg(feature = "terminal")]
    {
        a.terminal.show_error("Открытое сообщение".into());
        a.terminal.zoom = true;
    }
    for id in [0, 100, 99999] {
        let m = a.tray_menu(running());
        assert!(a.finish_tray_menu(null_mut(), m, id).is_empty());
        assert!(!a.visible && a.page == Settings);
        #[cfg(feature = "terminal")]
        assert!(a.terminal.message.is_some() && a.terminal.zoom);
    }
}
