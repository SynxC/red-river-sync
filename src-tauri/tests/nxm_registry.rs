use red_river_sync_lib::nxm_registry::{
    InMemoryNxmRegistryStore, NxmHandlerSnapshot, NxmProtocolStatus, NxmRegistrar,
    NxmRegistryError, NxmRegistryStore,
};

#[test]
fn register_snapshots_prior_vortex_handler_and_unregister_restores_it() {
    let vortex = NxmHandlerSnapshot {
        default_description: Some("URL:NXM Protocol".into()),
        url_protocol: Some(String::new()),
        command: r#""C:\Program Files\Black Tree Gaming Ltd\Vortex\Vortex.exe" -d "%1""#.into(),
    };
    let store = InMemoryNxmRegistryStore::with_existing(vortex.clone());
    let registrar = NxmRegistrar::new(store);
    let rrs_exe = r"C:\Users\Alex\AppData\Local\RedRiverSync\red-river-sync.exe";

    assert_eq!(
        registrar.status(rrs_exe).unwrap(),
        NxmProtocolStatus::RegisteredToOther {
            command: vortex.command.clone(),
        }
    );

    let registered = registrar.register(rrs_exe, None).unwrap();
    assert!(registered.enabled);
    assert_eq!(registered.previous_handler, Some(vortex.clone()));

    let expected_cmd = format!(r#""{rrs_exe}" "%1""#);
    assert_eq!(
        registrar.status(rrs_exe).unwrap(),
        NxmProtocolStatus::RegisteredToSelf {
            command: expected_cmd,
        }
    );

    // Re-registering while already registered to self must preserve the original Vortex backup.
    let reregistered = registrar
        .register(rrs_exe, registered.previous_handler.clone())
        .unwrap();
    assert!(reregistered.enabled);
    assert_eq!(reregistered.previous_handler, Some(vortex.clone()));

    // Unregister restores the exact Vortex snapshot.
    let unregistered = registrar
        .unregister(rrs_exe, reregistered.previous_handler.as_ref())
        .unwrap();
    assert!(!unregistered.enabled);
    assert_eq!(unregistered.previous_handler, None);

    assert_eq!(registrar.store().read_handler().unwrap(), Some(vortex.clone()));
    assert_eq!(
        registrar.status(rrs_exe).unwrap(),
        NxmProtocolStatus::RegisteredToOther {
            command: vortex.command,
        }
    );
}

#[test]
fn register_without_prior_handler_deletes_key_on_unregister() {
    let store = InMemoryNxmRegistryStore::empty();
    let registrar = NxmRegistrar::new(store);
    let rrs_exe = r"C:\Tools\red-river-sync.exe";

    assert_eq!(
        registrar.status(rrs_exe).unwrap(),
        NxmProtocolStatus::Unregistered
    );

    let registered = registrar.register(rrs_exe, None).unwrap();
    assert!(registered.enabled);
    assert_eq!(registered.previous_handler, None);
    assert!(matches!(
        registrar.status(rrs_exe).unwrap(),
        NxmProtocolStatus::RegisteredToSelf { .. }
    ));

    let unregistered = registrar.unregister(rrs_exe, None).unwrap();
    assert!(!unregistered.enabled);
    assert_eq!(registrar.store().read_handler().unwrap(), None);
    assert_eq!(
        registrar.status(rrs_exe).unwrap(),
        NxmProtocolStatus::Unregistered
    );
}

#[test]
fn rejects_empty_exe_path() {
    let registrar = NxmRegistrar::new(InMemoryNxmRegistryStore::empty());
    assert!(matches!(
        registrar.register("   ", None),
        Err(NxmRegistryError::InvalidExePath(_))
    ));
}

#[test]
fn unregister_does_not_clobber_another_handler_that_reclaimed_nxm() {
    let vortex = NxmHandlerSnapshot {
        default_description: Some("URL:NXM Protocol".into()),
        url_protocol: Some(String::new()),
        command: r#""C:\Vortex\Vortex.exe" -d "%1""#.into(),
    };
    let mo2 = NxmHandlerSnapshot {
        default_description: Some("URL:NXM Protocol".into()),
        url_protocol: Some(String::new()),
        command: r#""C:\MO2\nxmhandler.exe" "%1""#.into(),
    };
    let store = InMemoryNxmRegistryStore::with_existing(vortex.clone());
    let registrar = NxmRegistrar::new(store);
    let rrs_exe = r"C:\Tools\red-river-sync.exe";

    let registered = registrar.register(rrs_exe, None).unwrap();
    assert_eq!(registered.previous_handler, Some(vortex));

    // Another mod manager (MO2) reclaims nxm:// externally while RRS is toggled on.
    registrar.store().write_handler(&mo2).unwrap();

    // Toggling off in RRS must NOT overwrite MO2 with the stale Vortex backup or delete it.
    let unregistered = registrar
        .unregister(rrs_exe, registered.previous_handler.as_ref())
        .unwrap();
    assert!(!unregistered.enabled);
    assert_eq!(registrar.store().read_handler().unwrap(), Some(mo2));
}
