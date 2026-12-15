SNES shared-state fixtures (GPL-3.0-or-later, like our nostyra-test.sfc)
Both generated from test-assets/roms/nostyra-test.sfc with default options.
Start with 2048 zeroed SRAM bytes except byte 0 = 0x40. Run 60 frames with
no input and save slot 1. Loading restores byte 0 = 0x41 (boot counter).
Both Snes9x 1.63 af870e0 cores wrote snapshot 0014.
macOS arm64 nightly dylib SHA-256
f8176c8eb3df1a3bf7a537413e16f13d812227af4bfc8107f7868e427330293a
Android arm64 shared library SHA-256
abaa6cf645e8f5eb0e19bcc2bce66388825fe8c8d1896caa42f082049ec8813a

Regenerate from repo root with the Android build environment configured
and one ARM64 emulator running (set ANDROID_SERIAL if needed).

bash scripts/fetch-snes9x-core.sh
cargo test -p nostyra-runner --offline write_snes9x_desktop_state_fixture -- --ignored
(cd apps/launcher && npm run tauri -- android build --apk --target aarch64 --debug)
(cd apps/launcher/src-tauri/gen/android && ./gradlew :app:installUniversalDebug :app:installUniversalDebugAndroidTest -x :app:rustBuildUniversalDebug)
adb shell am instrument -w -e class com.nostyra.launcher.SharedCoreStateTest#writesAndroidFixtures -e writeFixture true com.nostyra.launcher.test/androidx.test.runner.AndroidJUnitRunner
# After OK (1 test)
for file in slot1.state slot1.json; do
  adb exec-out run-as com.nostyra.launcher cat files/state-fixture/snes9x/$file > test-assets/states/snes9x/android/$file
done

Update versions and hashes above and verify both directions.
cargo test -p nostyra-runner --offline runner_real_core_suite
(cd apps/launcher/src-tauri/gen/android && ./gradlew :app:connectedUniversalDebugAndroidTest -x :app:rustBuildUniversalDebug)
