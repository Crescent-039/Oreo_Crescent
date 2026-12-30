//! Connected, GPU-free resource preparation through the production saved-load
//! owner. The small authored worlds use retail Rules/ART/Battle/theater assets;
//! their setup is a persistence fixture, not a second fresh-scenario loader or
//! a native whole-world startup comparison.

use super::*;
use crate::map::source::test_support::TestDirectory;
use crate::rules::retail_ini_fixture::{retail_assets, retail_rules_owner};

/// Optional local replay of a player's save with their installed retail assets.
#[cfg(not(any(feature = "phobos", feature = "verax")))]
#[test]
#[ignore = "requires VERA20K_VERIFY_PLAYER_SAVE and its matching RA2_DIR"]
fn external_player_save_resumes_and_saves_again() {
    crate::test_fixture::on_game_stack(|| {
        let source =
            std::env::var_os("VERA20K_VERIFY_PLAYER_SAVE").expect("set the input save path");
        let (_, mut assets) = retail_assets().expect("set RA2_DIR to the matching assets");
        let mut owner = retail_rules_owner(&assets);
        verify_player_save(&source, &mut assets, &mut owner);
    });
}

/// The Studio client launches with a project folder and extension settings.
/// Reopen those inputs through the same route as the direct-spawn probe. A
/// stock-only owner must still reject a save that requires those extensions.
#[cfg(not(any(feature = "phobos", feature = "verax")))]
#[test]
#[ignore = "requires OREO_TERRAIN_TRIAL_SAVE, OREO_TERRAIN_TRIAL_DIR and OREO_TERRAIN_TRIAL_MOD"]
fn current_studio_battlefield_resumes_and_saves_again() {
    use crate::app::mods::{ModSwitch, launch_mod};
    use crate::assets::asset_manager::MediaArchiveMode;
    use crate::util::config::GameConfig;

    crate::test_fixture::on_game_stack(|| {
        let source = std::env::var_os("OREO_TERRAIN_TRIAL_SAVE").expect("current save");
        let root = std::path::PathBuf::from(
            std::env::var_os("OREO_TERRAIN_TRIAL_DIR").expect("Studio play directory"),
        );
        let folder = std::env::var("OREO_TERRAIN_TRIAL_MOD").expect("project folder");
        let config = GameConfig::load_from(&root, &root.join("Oreo.exe")).unwrap();
        let project = launch_mod(&config.paths, Some(&ModSwitch::Use(folder))).unwrap();
        let (mut process, ..) = crate::app::spawn_probe::load_process_sources(
            &config,
            Default::default(),
            MediaArchiveMode::STOCK_DIGITAL,
            project,
            crate::util::ares_launch::GAME_ARES_SETTING,
            false,
        )
        .unwrap();
        let (assets, owner, _) = process.manager_and_rules_with_tile_cache();
        let assets = assets.expect("project assets");
        let _reading = crate::rules::ares_switch::read_ares_way(assets.ships_ares());
        verify_player_save(&source, assets, owner.expect("project rules"));
    });
}

#[cfg(not(any(feature = "phobos", feature = "verax")))]
fn verify_player_save(
    source: &std::ffi::OsStr,
    assets: &mut AssetManager,
    owner: &mut NativeRulesProcessOwner,
) {
    let bytes = std::fs::read(source).expect("read player save");
    let header = GameSnapshot::read_metadata(&bytes).expect("read player save header");
    let directory = TestDirectory::new("external-player-save");
    let repository = SaveRepository::at(directory.path().to_owned());
    let copy = repository.write_named("input.sav", &bytes).unwrap();
    drop(bytes);
    let player = std::cell::Cell::new(None);
    super::release_save_tests::resume_player_file(
        &repository,
        &copy,
        assets,
        owner,
        &MainRng::new(1),
        |runtime| {
            let session = runtime.simulation.session();
            assert_eq!(session.map_name(), header.map_name);
            assert_eq!(session.tick(), header.tick);
            player.set(Some(session.current_house().expect("saved player House")));
            let due = runtime.simulation.take_due_commands();
            runtime
                .advance_frame_for_tooling(&due, 67)
                .expect("advance resumed game");
            assert_eq!(runtime.simulation.session().tick(), header.tick + 1);
        },
        |sim| {
            assert_eq!(sim.session().map_name(), header.map_name);
            assert_eq!(sim.session().tick(), header.tick + 1);
            assert_eq!(sim.session().current_house(), player.get());
        },
    );
}
