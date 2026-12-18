//! Wrap the ARM64 player in an Xcode application target. Project-controlled
//! strings go in the plist, never into the build script.
use super::Project;
use anyhow::Result;
use std::{fs, path::Path};

pub(super) fn write_project(p: &Project, root: &Path) -> Result<()> {
    let version = semver::Version::parse(&p.build.version)?;
    let bundle = if p.platform.macos.bundle_id.is_empty() {
        format!("engine.whatever.game.{}", p.game_id().replace('_', "-"))
    } else {
        p.platform.macos.bundle_id.clone()
    };
    anyhow::ensure!(
        bundle
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-')),
        "Invalid Mac bundle ID"
    );
    let name = p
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
        r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
  <key>com.apple.security.app-sandbox</key><true/>
  <key>com.apple.security.network.client</key><true/>
  <key>com.apple.security.network.server</key><true/>
  <key>com.apple.security.cs.allow-jit</key><true/>
</dict></plist>"#,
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
mac="$TARGET_BUILD_DIR/$EXECUTABLE_FOLDER_PATH"
res="$TARGET_BUILD_DIR/$UNLOCALIZED_RESOURCES_FOLDER_PATH"
mkdir -p "$mac" "$res"
install -m 755 bin/Whatever "$mac/$EXECUTABLE_NAME"
cp bin/native-libraries.json "$mac/"
for lib in bin/*.dylib; do
    test -f "$lib" || continue
    output="$mac/${lib##*/}"
    install -m 755 "$lib" "$output"
    codesign --force --sign "${EXPANDED_CODE_SIGN_IDENTITY:--}" --timestamp=none "$output"
done
for folder in mods packs branding; do
    if test -d "$folder"; then
        mkdir -p "$res/$folder"
        rsync -a --delete "$folder/" "$res/$folder/"
    fi
done
cp whatever.wproject LICENSE RUNTIME-LICENSES.md "$res/"
iconutil -c icns Game.iconset -o "$res/Game.icns"
"#;
    let dir = root.join("Game.xcodeproj");
    fs::create_dir(&dir)?;
    fs::write(
        dir.join("project.pbxproj"),
        PROJECT
            .replace("@SETTINGS@", &settings)
            .replace("@SCRIPT@", &serde_json::to_string(script)?),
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
        A00000000000000000000006 = { isa = PBXShellScriptBuildPhase; alwaysOutOfDate = 1; buildActionMask = 2147483647; files = (); name = "Embed game and player"; runOnlyForDeploymentPostprocessing = 0; shellPath = /bin/sh; shellScript = @SCRIPT@; };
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
