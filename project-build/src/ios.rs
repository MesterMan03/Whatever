use crate::mobile::xml;
use anyhow::Result;
use std::{fs, path::Path};
use whatever_engine::project::{self, Project};

pub(super) fn package(
    p: &Project,
    version: &semver::Version,
    root: &Path,
    kit: &Path,
) -> Result<String> {
    // The executable occupies Game.app/Game. Keep the resource directory distinct.
    fs::rename(root.join("Game"), root.join("GameData"))?;
    p.platform.validate()?;
    let id = if p.platform.ios.bundle_id.is_empty() {
        format!("engine.whatever.game.{}", p.game_id().replace('_', "-"))
    } else {
        p.platform.ios.bundle_id.clone()
    };
    let mut swift = include_str!("../resources/ios/Game.swift").to_owned();
    swift.push('\n');
    swift.push_str(include_str!("../resources/ios/AppleServices.swift"));
    swift.push('\n');
    swift.push_str(include_str!("../resources/ios/Quic.swift"));
    let (entitlements, framework, frame) = if p.platform.ios.game_center {
        fs::write(
            root.join("Game.entitlements"),
            include_bytes!("../resources/ios/Game.entitlements"),
        )?;
        swift.push('\n');
        swift.push_str(include_str!("../resources/ios/GameCenter.swift"));
        (
            "CODE_SIGN_ENTITLEMENTS = Game.entitlements;",
            " -framework GameKit",
            "if attached, let window { GameCenterHost.shared.frame(in: window) }",
        )
    } else {
        ("", "", "")
    };
    let settings = format!(
        r#"
        ASSETCATALOG_COMPILER_APPICON_NAME = AppIcon;
        CODE_SIGN_STYLE = Automatic;
        {entitlements}
        INFOPLIST_FILE = Info.plist;
        PRODUCT_BUNDLE_IDENTIFIER = "{id}";
        PRODUCT_NAME = Game;
        SUPPORTED_PLATFORMS = iphoneos;
        TARGETED_DEVICE_FAMILY = 1;
        SWIFT_VERSION = 6.0;
        SWIFT_OBJC_BRIDGING_HEADER = GameBridge.h;
        SWIFT_OPTIMIZATION_LEVEL = "-O";
        LIBRARY_SEARCH_PATHS = ("$(inherited)", "$(PROJECT_DIR)");
        OTHER_LDFLAGS = "$(inherited) -lc++ -lz -liconv -lresolv -framework JavaScriptCore -framework UIKit -framework Foundation -framework QuartzCore -framework Metal -framework MetalKit -framework Security -framework Network -framework CryptoKit -framework AVFAudio -framework CoreGraphics -framework CoreText -framework CoreFoundation -framework SystemConfiguration -framework AudioToolbox -framework AVFoundation -framework CoreAudio -framework CoreVideo -framework CoreMedia -framework GameController -framework CoreMotion{framework}";
    "#
    );
    let proj = root.join("Game.xcodeproj");
    fs::create_dir(&proj)?;
    fs::write(
        proj.join("project.pbxproj"),
        include_str!("../resources/ios/project.pbxproj").replace("@SETTINGS@", &settings),
    )?;
    fs::write(
        root.join("Info.plist"),
        include_str!("../resources/ios/Info.plist")
            .replace("@BUILD_NUMBER@", &p.build_number().to_string())
            .replace(
                "@ENCRYPTION_DECLARATION@",
                match p.platform.ios.uses_non_exempt_encryption {
                    None => "",
                    Some(false) => "<key>ITSAppUsesNonExemptEncryption</key><false/>",
                    Some(true) => "<key>ITSAppUsesNonExemptEncryption</key><true/>",
                },
            )
            .replace(
                "@VERSION@",
                &format!("{}.{}.{}", version.major, version.minor, version.patch),
            )
            .replace(
                "@NAME@",
                &xml(if p.platform.ios.label.trim().is_empty() {
                    &p.name
                } else {
                    p.platform.ios.label.trim()
                }),
            ),
    )?;
    fs::write(
        root.join("Game.swift"),
        swift.replace("// @GAME_CENTER_FRAME@", frame),
    )?;
    fs::write(
        root.join("GameBridge.h"),
        include_bytes!("../resources/ios/GameBridge.h"),
    )?;
    // Pin the VM next to the executable inside the signed app, outside mod data.
    fs::write(
        root.join("native-libraries.json"),
        serde_json::to_vec(&serde_json::json!({"format":1,"script_vm":p.build.script_vm.id()}))?,
    )?;
    let lib = "libwhatever_mobile.a";
    if kit.join(lib).is_file() {
        fs::copy(kit.join(lib), root.join(lib))?;
    } else {
        // A checkout can supply the exact player sources for testing before its release.
        fs::copy(kit.join("source.zip"), root.join("source.zip"))?;
        fs::write(
            root.join("build-player.sh"),
            include_bytes!("../resources/ios/build-player.sh"),
        )?;
    }
    let assets = root.join("Assets.xcassets");
    let icons = assets.join("AppIcon.appiconset");
    fs::create_dir_all(&icons)?;
    fs::write(
        assets.join("Contents.json"),
        r#"{"info":{"author":"xcode","version":1}}"#,
    )?;
    fs::write(
        icons.join("Contents.json"),
        r#"{"images":[{"filename":"Icon.png","idiom":"universal","platform":"ios","size":"1024x1024"}],"info":{"author":"xcode","version":1}}"#,
    )?;
    project::game_icon(p)?
        .resize_to_fill(1024, 1024, image::imageops::FilterType::Lanczos3)
        .to_rgb8()
        .save(icons.join("Icon.png"))?;
    fs::write(
        root.join("README.md"),
        include_str!("../resources/ios/README.md"),
    )?;
    Ok(id)
}
