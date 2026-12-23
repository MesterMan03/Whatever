//! Wrap the ARM64 player in an Xcode application target. Project-controlled
//! strings go in the plist, never into the build script.
use super::{AppleSettings, Distribution, Project};
use anyhow::Result;
use std::{fs, path::Path};

pub(super) fn write_project(p: &Project, root: &Path) -> Result<()> {
    let version = semver::Version::parse(&p.game.version)?;
    let bundle = if p.platform.macos.bundle_id.is_empty() {
        p.platform.apple.identifier(&p.game_id())
    } else {
        p.platform.macos.bundle_id.clone()
    };
    anyhow::ensure!(
        bundle
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-')),
        "Invalid Mac bundle ID"
    );
    let apple = &p.platform.apple;
    let app_store = p.distribution() == Distribution::AppStore;
    let encryption = if app_store {
        apple.encryption_plist()
    } else {
        ""
    };
    let distribution_entitlements = match p.distribution() {
        Distribution::AppStore => {
            r#"<key>com.apple.security.app-sandbox</key><true/>
  <key>com.apple.security.network.client</key><true/>
  <key>com.apple.security.network.server</key><true/>"#
        }
        // Steam's overlay needs to load its own library into the game process.
        Distribution::Steam => {
            r#"<key>com.apple.security.cs.disable-library-validation</key><true/>
  <key>com.apple.security.cs.allow-dyld-environment-variables</key><true/>"#
        }
        Distribution::Standalone => "",
        Distribution::MicrosoftStore => anyhow::bail!("Microsoft Store requires a Windows export"),
    };
    let (capability, host, host_output) = if app_store && apple.game_center {
        fs::write(
            root.join("GameCenter.swift"),
            AppleSettings::GAME_CENTER_SWIFT,
        )?;
        (
            AppleSettings::GAME_CENTER_ENTITLEMENT,
            r#"frameworks="$TARGET_BUILD_DIR/$FRAMEWORKS_FOLDER_PATH"
mkdir -p "$frameworks"
host="$frameworks/libWhateverGameCenter.dylib"
xcrun --sdk macosx swiftc -emit-library -parse-as-library -swift-version 6 -O \
    -target "arm64-apple-macos${MACOSX_DEPLOYMENT_TARGET}" -framework GameKit \
    -Xlinker -install_name -Xlinker @rpath/libWhateverGameCenter.dylib GameCenter.swift -o "$host"
sign_library "$host"
"#,
            r#", "$(TARGET_BUILD_DIR)/$(FRAMEWORKS_FOLDER_PATH)/libWhateverGameCenter.dylib""#,
        )
    } else {
        ("", "", "")
    };
    let name = p
        .game
        .name
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    let settings = format!(
        r#"
        ARCHS = arm64;
        SDKROOT = macosx;
        SUPPORTED_PLATFORMS = macosx;
        MACOSX_DEPLOYMENT_TARGET = 13.0;
        PRODUCT_NAME = Game;
        PRODUCT_BUNDLE_IDENTIFIER = "{bundle}";
        CODE_SIGN_STYLE = Automatic;
        CODE_SIGN_ENTITLEMENTS = Game.entitlements;
        ENABLE_HARDENED_RUNTIME = YES;
        ENABLE_USER_SCRIPT_SANDBOXING = NO;
        INFOPLIST_FILE = Info.plist;
        COPY_PHASE_STRIP = NO;
    "#
    );
    fs::write(
        root.join("Info.plist"),
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
  <key>CFBundleIdentifier</key><string>$(PRODUCT_BUNDLE_IDENTIFIER)</string>
  <key>CFBundleExecutable</key><string>$(EXECUTABLE_NAME)</string>
  <key>CFBundleName</key><string>{name}</string>
  <key>CFBundleDisplayName</key><string>{name}</string>
  <key>CFBundleShortVersionString</key><string>{}.{}.{}</string>
  <key>CFBundleVersion</key><string>{}</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  {encryption}
  <key>CFBundleIconFile</key><string>Game.icns</string>
  <key>LSApplicationCategoryType</key><string>public.app-category.games</string>
  <key>NSHighResolutionCapable</key><true/>
</dict></plist>"#,
            version.major,
            version.minor,
            version.patch,
            p.build_number()
        ),
    )?;
    fs::write(
        root.join("Game.entitlements"),
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
  {capability}
  {distribution_entitlements}
  <key>com.apple.security.cs.allow-jit</key><true/>
</dict></plist>"#
        ),
    )?;
    let icons = root.join("Game.iconset");
    fs::create_dir(&icons)?;
    let image = super::game_icon(p)?;
    for px in [16, 32, 128, 256, 512] {
        for (scale, suffix) in [(1, ""), (2, "@2x")] {
            let size = px * scale;
            image
                .resize_exact(size, size, image::imageops::FilterType::Lanczos3)
                .save(icons.join(format!("icon_{px}x{px}{suffix}.png")))?;
        }
    }
    let script = r#"set -eu
cd "$PROJECT_DIR"
sign_library() {
    # Keep the default secure timestamp for Developer ID distribution.
    codesign --force --sign "${EXPANDED_CODE_SIGN_IDENTITY:--}" --options runtime "$1"
}
mac="$TARGET_BUILD_DIR/$EXECUTABLE_FOLDER_PATH"
res="$TARGET_BUILD_DIR/$UNLOCALIZED_RESOURCES_FOLDER_PATH"
mkdir -p "$mac" "$res"
install -m 755 bin/Whatever "$mac/$EXECUTABLE_NAME"
# Remove the old location from incremental builds before Xcode signs nested code.
rm -f "$mac/native-libraries.json"
cp bin/native-libraries.json "$res/"
for lib in bin/*.dylib; do
    test -f "$lib" || continue
    output="$mac/${lib##*/}"
    install -m 755 "$lib" "$output"
    sign_library "$output"
done
for folder in mods packs branding script-cache; do
    if test -d "$folder"; then
        mkdir -p "$res/$folder"
        rsync -a --delete "$folder/" "$res/$folder/"
    fi
done
cp whatever.wproject build.json LICENSE RUNTIME-LICENSES.md "$res/"
iconutil -c icns Game.iconset -o "$res/Game.icns"
@GAME_CENTER@"#
        .replace("@GAME_CENTER@", host);
    let dir = root.join("Game.xcodeproj");
    fs::create_dir(&dir)?;
    fs::write(
        dir.join("project.pbxproj"),
        PROJECT
            .replace("@SETTINGS@", &settings)
            .replace("@HOST_OUTPUT@", host_output)
            .replace("@SCRIPT@", &serde_json::to_string(&script)?),
    )?;
    Ok(())
}

const PROJECT: &str = r#"// !$*UTF8*$!
{
    archiveVersion = 1;
    classes = {};
    objectVersion = 56;
    objects = {
        A00000000000000000000001 = { isa = PBXProject; buildConfigurationList = A00000000000000000000010; compatibilityVersion = "Xcode 14.0"; developmentRegion = en; knownRegions = (en, Base); mainGroup = A00000000000000000000002; productRefGroup = A00000000000000000000003; projectDirPath = ""; projectRoot = ""; targets = (A00000000000000000000004); };
        A00000000000000000000002 = { isa = PBXGroup; children = (A00000000000000000000003); sourceTree = "<group>"; };
        A00000000000000000000003 = { isa = PBXGroup; children = (A00000000000000000000005); name = Products; sourceTree = "<group>"; };
        A00000000000000000000004 = { isa = PBXNativeTarget; buildConfigurationList = A00000000000000000000011; buildPhases = (A00000000000000000000006); buildRules = (); dependencies = (); name = Game; productName = Game; productReference = A00000000000000000000005; productType = "com.apple.product-type.application"; };
        A00000000000000000000005 = { isa = PBXFileReference; explicitFileType = wrapper.application; path = Game.app; sourceTree = BUILT_PRODUCTS_DIR; };
        A00000000000000000000006 = { isa = PBXShellScriptBuildPhase; alwaysOutOfDate = 1; buildActionMask = 2147483647; files = (); name = "Embed game and player"; outputPaths = ("$(TARGET_BUILD_DIR)/$(EXECUTABLE_PATH)", "$(TARGET_BUILD_DIR)/$(UNLOCALIZED_RESOURCES_FOLDER_PATH)/native-libraries.json"@HOST_OUTPUT@); runOnlyForDeploymentPostprocessing = 0; shellPath = /bin/sh; shellScript = @SCRIPT@; };
        A00000000000000000000010 = { isa = XCConfigurationList; buildConfigurations = (A00000000000000000000012, A00000000000000000000013); defaultConfigurationIsVisible = 0; defaultConfigurationName = Release; };
        A00000000000000000000011 = { isa = XCConfigurationList; buildConfigurations = (A00000000000000000000014, A00000000000000000000015); defaultConfigurationIsVisible = 0; defaultConfigurationName = Release; };
        A00000000000000000000012 = { isa = XCBuildConfiguration; name = Debug; buildSettings = { SDKROOT = macosx; }; };
        A00000000000000000000013 = { isa = XCBuildConfiguration; name = Release; buildSettings = { SDKROOT = macosx; }; };
        A00000000000000000000014 = { isa = XCBuildConfiguration; name = Debug; buildSettings = { @SETTINGS@ }; };
        A00000000000000000000015 = { isa = XCBuildConfiguration; name = Release; buildSettings = { @SETTINGS@ }; };
    };
    rootObject = A00000000000000000000001;
}
"#;
