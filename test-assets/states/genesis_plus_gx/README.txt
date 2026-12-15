Genesis Plus GX shared states (GPL-3.0-or-later, like the test ROMs)
Android ARM64 and macOS ARM64 use Genesis Plus GX v1.7.4 51348f6, default
options, snapshot header GENPLUS-GX 1.7.6. Desktop nightly dylib SHA-256
b8b91b16f925d5ef94643ee776e4522248397808b5e4842aa678bd66e018f060

Boot test-assets/roms/nostyra-test.gen or nostyra-test.sms with no save
file or input. Run 60 frames and save slot 1. For both ROMs the counter
at system RAM byte 0 is 59. After loading, check 59 and then 89 after
another 30 frames. Cartridge SRAM is outside the serialized state.

Regenerate from the repo root with the Android build environment configured
and ANDROID_SERIAL set to the ARM64 emulator.

bash scripts/fetch-genesis-plus-gx-core.sh
cargo test -p nostyra-runner --offline write_genesis_plus_gx -- --ignored
(cd apps/launcher && npm run tauri -- android build --apk --target aarch64 --debug)
(cd apps/launcher/src-tauri/gen/android && ./gradlew :app:installUniversalDebug :app:installUniversalDebugAndroidTest -x :app:rustBuildUniversalDebug)
adb shell am instrument -w -e class com.nostyra.launcher.SharedCoreStateTest#writesAndroidFixtures -e writeFixture true com.nostyra.launcher.test/androidx.test.runner.AndroidJUnitRunner
# After OK (1 test)
for ext in gen sms; do
  for file in slot1.state slot1.json; do
    adb exec-out run-as com.nostyra.launcher cat files/state-fixture/genesis_plus_gx/$ext/$file > test-assets/states/genesis_plus_gx/$ext/android/$file
  done
done

Update versions and hashes above and verify both directions.
cargo test -p nostyra-runner --offline runner_real_core_suite_genesis_plus_gx
(cd apps/launcher/src-tauri/gen/android && ./gradlew :app:connectedUniversalDebugAndroidTest -x :app:rustBuildUniversalDebug)
