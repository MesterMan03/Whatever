//! Microsoft Store PC exports use the desktop player and the local GDK.
use crate::kits::Stage;
use anyhow::{Context, Result, ensure};
use image::{Rgba, RgbaImage, imageops};
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};
use whatever_engine::project::{
    BuildTarget, MicrosoftStoreSettings, Project, display_path, game_icon, portable_path,
};

/// Never take a tool path from project files or search relative to the game.
pub fn makepkg() -> Result<PathBuf> {
    ensure!(
        cfg!(windows),
        "Microsoft Store export requires a Windows host with the Microsoft GDK"
    );
    if let Some(path) = env::var_os("WHATEVER_MAKEPKG") {
        let path = PathBuf::from(path);
        ensure!(
            path.is_absolute() && path.is_file(),
            "WHATEVER_MAKEPKG must point to the installed makepkg.exe"
        );
        return Ok(path);
    }
    let paths = env::var_os("PATH").unwrap_or_default();
    ["GameDK", "GRDKLatest"].into_iter().filter_map(env::var_os)
        .map(|dir| PathBuf::from(dir).join("bin"))
        .chain(["ProgramFiles(x86)", "ProgramFiles"].into_iter().filter_map(env::var_os)
            .map(|dir| PathBuf::from(dir).join("Microsoft GDK/bin")))
        .chain(env::split_paths(&paths))
        .map(|dir| dir.join("makepkg.exe"))
        .find(|path| path.is_absolute() && path.is_file())
        .context("Install Microsoft GDK (October 2026 or later) or set WHATEVER_MAKEPKG to its makepkg.exe")
}

pub fn validate_identity(s: &MicrosoftStoreSettings) -> Result<()> {
    if s.is_empty() {
        return Ok(());
    }
    ensure!(
        (3..=50).contains(&s.package_name.len())
            && s.package_name
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'.')),
        "Enter the Partner Center package name (3–50 letters, digits, periods or hyphens)"
    );
    ensure!(
        s.publisher.starts_with("CN=") && !s.publisher[3..].trim().is_empty(),
        "Enter the Partner Center publisher identity, including CN="
    );
    ensure!(
        !s.publisher_display_name.trim().is_empty(),
        "Enter the publisher display name"
    );
    ensure!(
        s.store_id.len() == 12
            && s.store_id
                .bytes()
                .all(|b| b"0123456789BCDFGHJKLMNPQRSTVWXZ".contains(&b.to_ascii_uppercase())),
        "Enter the 12-character Store ID from Partner Center"
    );
    ensure!(
        s.title_id.is_empty() == s.msa_app_id.is_empty(),
        "Supply both Title ID and MSA App ID, or leave both empty"
    );
    ensure!(
        s.title_id.is_empty()
            || (s.title_id.len() == 8 && s.title_id.bytes().all(|c| c.is_ascii_hexdigit())),
        "Title ID must contain eight hexadecimal digits"
    );
    ensure!(
        s.content_id.is_empty()
            || (s.content_id.len() == 36
                && s.content_id.bytes().enumerate().all(|(i, c)| {
                    if matches!(i, 8 | 13 | 18 | 23) {
                        c == b'-'
                    } else {
                        c.is_ascii_hexdigit()
                    }
                })),
        "Use the content GUID from the submitted package or leave Content ID empty"
    );
    Ok(())
}

/// The fourth field belongs to the Store. Rebuilding the same game version
/// still needs a newer identity version, so use the Windows counter in field 3.
pub fn package_version(version: &str, number: u32) -> Result<String> {
    let v = semver::Version::parse(version).context("Invalid game version")?;
    ensure!(
        v.major <= 65535 && v.minor <= 65535 && number <= 65535,
        "Microsoft Store package version fields cannot exceed 65535"
    );
    Ok(format!("{}.{}.{number}.0", v.major, v.minor))
}

fn xml(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

fn manifest(project: &Project, launcher: &str, version: &str) -> String {
    let settings = &project.platform.microsoft_store;
    let (name, publisher, company, mut ids) = if settings.is_empty() {
        let hash = format!("{:x}", Sha256::digest(project.game_id().as_bytes()));
        let company = project.game.company.trim();
        (
            format!("Whatever.Local.{}", &hash[..20]),
            "CN=Whatever Local".to_owned(),
            if company.is_empty() {
                "Local Development"
            } else {
                company
            },
            String::new(),
        )
    } else {
        (
            xml(&settings.package_name),
            xml(&settings.publisher),
            settings.publisher_display_name.as_str(),
            format!("<StoreId>{}</StoreId>", xml(&settings.store_id)),
        )
    };
    if !settings.title_id.is_empty() {
        ids.push_str(&format!(
            "<MSAAppId>{}</MSAAppId><TitleId>{}</TitleId>",
            xml(&settings.msa_app_id),
            xml(&settings.title_id)
        ));
    }
    format!(
        r##"<?xml version="1.0" encoding="utf-8"?>
<Game configVersion="1">
  <Identity Name="{name}" Publisher="{publisher}" Version="{version}"/>
  {ids}
  <Resources><Resource Language="en-US"/></Resources>
  <ExecutableList><Executable Name="{launcher}" Id="Game"/></ExecutableList>
  <ShellVisuals DefaultDisplayName="{title}" PublisherDisplayName="{company}"
    Description="{title}" BackgroundColor="#1B2028"
    StoreLogo="branding\StoreLogo.png" Square150x150Logo="branding\Logo.png"
    Square44x44Logo="branding\SmallLogo.png" SplashScreenImage="branding\Splash.png"/>
  <DesktopRegistration>
    <DependencyList><KnownDependency Name="VC14"/></DependencyList>
    <ProcessorArchitecture>x64</ProcessorArchitecture>
  </DesktopRegistration>
</Game>
"##,
        launcher = xml(launcher),
        title = xml(&project.game.name),
        company = xml(company)
    )
}

fn artwork(project: &Project, layout: &Path) -> Result<()> {
    let icon = game_icon(project)?;
    let branding = layout.join("branding");
    for (name, size) in [("StoreLogo", 100), ("Logo", 150), ("SmallLogo", 44)] {
        let mut tile = RgbaImage::new(size, size);
        let logo = icon
            .resize(size, size, imageops::FilterType::Lanczos3)
            .to_rgba8();
        imageops::overlay(
            &mut tile,
            &logo,
            ((size - logo.width()) / 2).into(),
            ((size - logo.height()) / 2).into(),
        );
        tile.save(branding.join(format!("{name}.png")))?;
    }
    let logo = icon
        .resize(384, 384, imageops::FilterType::Lanczos3)
        .to_rgba8();
    let mut splash = RgbaImage::from_pixel(1920, 1080, Rgba([27, 32, 40, 255]));
    imageops::overlay(
        &mut splash,
        &logo,
        ((1920 - logo.width()) / 2).into(),
        ((1080 - logo.height()) / 2).into(),
    );
    splash.save(branding.join("Splash.png"))?;
    Ok(())
}

pub(super) struct Package<'a> {
    project: &'a Project,
    tool: PathBuf,
    version: String,
}

impl<'a> Package<'a> {
    pub fn prepare(project: &'a Project) -> Result<Self> {
        ensure!(
            project.build.target.concrete() == BuildTarget::Windows
                && project.platform.steam.app_id.is_none(),
            "Microsoft Store requires a Windows x64 export without Steam"
        );
        validate_identity(&project.platform.microsoft_store)?;
        Ok(Self {
            project,
            version: package_version(&project.game.version, project.build_number())?,
            tool: makepkg()?,
        })
    }

    pub fn pack(
        self,
        layout: &Path,
        launcher: &str,
        progress: &mut impl FnMut(String),
    ) -> Result<()> {
        let project = self.project;
        let settings = &project.platform.microsoft_store;
        progress(format!(
            "Microsoft Store PC {} · {}",
            self.version,
            display_path(&self.tool)
        ));
        if settings.is_empty() {
            progress(
                "Using a local test identity. Enter Partner Center settings before submission."
                    .into(),
            );
        }
        fs::write(
            layout.join("MicrosoftGame.config"),
            manifest(project, launcher, &self.version),
        )?;
        artwork(project, layout)?;
        // MakePkg must not see its own output when it scans the layout.
        let temp = Stage::new(layout.parent().context("missing packaging directory")?)?;
        let output = temp.0.join("Store");
        fs::create_dir(&output)?;
        let mut command = Command::new(self.tool);
        whatever_platform::tooling::background_command(&mut command);
        command
            .args([
                "pack",
                "/pc",
                "/msixvc2",
                "/loggable",
                "/skipsymbolbundling",
                "/validationcritical",
                "/d",
            ])
            .arg(portable_path(layout))
            .arg("/pd")
            .arg(portable_path(&output));
        if !settings.content_id.is_empty() {
            command.arg("/contentid").arg(&settings.content_id);
        }
        let result = command.output().context("Start GDK MakePkg")?;
        let log = format!(
            "{}\n{}",
            String::from_utf8_lossy(&result.stdout),
            String::from_utf8_lossy(&result.stderr)
        );
        for line in log.lines().filter(|line| !line.trim().is_empty()) {
            progress(line.to_owned());
        }
        if !result.status.success() {
            let reason = log
                .lines()
                .find(|line| line.contains("error:") || line.contains("Failure:"))
                .or_else(|| log.lines().find(|line| !line.trim().is_empty()))
                .unwrap_or("See the build log");
            anyhow::bail!("MakePkg failed ({}): {reason}", result.status);
        }
        let mut artifacts = Vec::new();
        for entry in fs::read_dir(&output)? {
            let path = entry?.path();
            if path.is_file() && path.metadata()?.len() > 0 {
                artifacts.push(path);
            }
        }
        for ext in ["msixvc", "ekb", "xml"] {
            let path = artifacts
                .iter()
                .find(|p| p.extension().is_some_and(|s| s.eq_ignore_ascii_case(ext)))
                .with_context(|| format!("MakePkg did not produce the expected .{ext} file"))?;
            if ext == "xml" {
                let report = fs::read_to_string(path)?;
                ensure!(
                    report.contains("<TotalFailures>0</TotalFailures>"),
                    "GDK submission validation failed. See the MakePkg errors in the build log."
                );
            }
        }
        fs::rename(output, layout.join("Store"))?;
        progress("GDK validation passed. The Store folder contains the MSIXVC package, key and validation report.".into());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use whatever_engine::project::{Distribution, create_project, default_core};

    #[test]
    fn store_identity_is_optional_but_partial_values_are_rejected() -> Result<()> {
        let mut settings = MicrosoftStoreSettings::default();
        validate_identity(&settings)?;
        settings.package_name = "Example.Game".into();
        assert!(validate_identity(&settings).is_err());
        settings.publisher = "CN=Example".into();
        settings.publisher_display_name = "Example".into();
        settings.store_id = "9ZZZZZZZZZZZ".into();
        validate_identity(&settings)?;
        settings.msa_app_id = "0000000000000001".into();
        assert!(validate_identity(&settings).is_err());
        settings.title_id = "00000001".into();
        settings.content_id = "11111111-2222-3333-4444-555555555555".into();
        validate_identity(&settings)?;
        settings.content_id.push('!');
        assert!(validate_identity(&settings).is_err());
        assert_eq!(package_version("1.2.3-beta", 42)?, "1.2.42.0");
        assert!(package_version("1.2.3", 65536).is_err());
        Ok(())
    }

    #[test]
    fn windows_store_shares_counter_and_uses_the_branded_launcher() -> Result<()> {
        let temp = Stage::new(&env::temp_dir())?;
        let mut project = create_project(
            &temp.0.join("game"),
            "store_fixture",
            "A & B",
            &default_core()?,
        )?;
        project.platform.steam.app_id = Some(480);
        project.build.target = BuildTarget::Linux;
        assert!(project.select_distribution("microsoft-store").is_err());
        project.build.target = BuildTarget::Windows;
        project
            .build
            .numbers
            .insert(BuildTarget::Windows.counter_key(), 11);
        project.save()?;
        project.select_distribution("microsoft-store")?;
        assert_eq!(project.distribution(), Distribution::MicrosoftStore);
        assert_eq!(project.platform.steam.app_id, None);
        assert_eq!(
            Project::open(&project.path)?.platform.steam.app_id,
            Some(480)
        );
        assert_eq!(project.next_number(BuildTarget::Windows)?, 12);
        let xml = manifest(&project, "A & B.exe", "1.2.12.0");
        assert!(xml.contains("A &amp; B.exe") && xml.contains("Whatever.Local."));
        assert!(!xml.contains("<StoreId>"));
        let settings = &mut project.platform.microsoft_store;
        settings.package_name = "Studio.Game".into();
        settings.publisher = "CN=Example".into();
        settings.publisher_display_name = "A & B".into();
        settings.store_id = "9ZZZZZZZZZZZ".into();
        settings.title_id = "1234abcd".into();
        settings.msa_app_id = "0000000000000001".into();
        project.save()?;
        let reopened = Project::open(&project.path)?;
        let xml = manifest(&reopened, "A & B.exe", "1.2.12.0");
        assert!(xml.contains("PublisherDisplayName=\"A &amp; B\""));
        assert!(xml.contains("<StoreId>9ZZZZZZZZZZZ</StoreId>"));
        assert!(xml.contains("<TitleId>1234abcd</TitleId>"));
        assert!(!xml.contains("Whatever.Local."));
        Ok(())
    }
}
