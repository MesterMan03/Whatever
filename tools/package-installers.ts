import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import {
  copyFileSync,
  cpSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  readdirSync,
  rmSync,
  statSync,
  symlinkSync,
  writeFileSync,
} from "node:fs";
import { basename, dirname, join, relative, resolve } from "node:path";
import { tmpdir } from "node:os";
import { checkVersions } from "./check-versions.ts";

function run(command: string, args: string[]): string {
  const result = spawnSync(command, args, {
    encoding: "utf8",
    windowsHide: true,
    maxBuffer: 16 * 1024 * 1024,
  });
  if (result.status !== 0)
    throw Error(`${command}: ${result.stdout ?? ""}${result.stderr ?? ""}`, {
      cause: result.error,
    });
  return result.stdout;
}

const xml = (value: string): string =>
  value
    .replaceAll("&", "&amp;")
    .replaceAll('"', "&quot;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;");
const id = (prefix: string, path: string): string =>
  prefix + createHash("sha256").update(path.toLowerCase()).digest("hex").slice(0, 24);

function entries(root: string): string[] {
  return readdirSync(root, { withFileTypes: true })
    .sort((a, b) => a.name.localeCompare(b.name))
    .flatMap((entry) => {
      const path = join(root, entry.name);
      if (entry.isSymbolicLink()) throw Error(`Installer source contains a symbolic link ${path}`);
      return entry.isDirectory() ? entries(path) : [path];
    });
}

function archiveAssociations(file: string): string {
  const clsid = "{1E058DF4-D9FF-44CD-8CB2-640C06761A63}";
  const progId = "WhateverEngine.Archive";
  const value = (key: string, data: string, name?: string, type = "string") =>
    `<RegistryValue Root="HKLM" Key="Software\\Classes\\${key}" ${name ? `Name="${name}"` : ""} Type="${type}" Value="${xml(data)}"/>`;
  const server = `CLSID\\${clsid}`;
  const open = `${progId}\\shell\\open\\command`;
  return [
    value(server, "Whatever archive"),
    value(`${server}\\InprocServer32`, `[#${file}]`),
    value(`${server}\\InprocServer32`, "Apartment", "ThreadingModel"),
    value(`${server}\\ProgID`, progId),
    // CATID_BrowsableShellExt lets the filesystem bind an archive as a folder.
    value(`${server}\\Implemented Categories\\{00021490-0000-0000-C000-000000000046}`, ""),
    value(`${server}\\ShellFolder`, String(0x20000000), "Attributes", "integer"), // SFGAO_FOLDER
    value(progId, "Whatever archive"),
    value(`${progId}\\CLSID`, clsid),
    value(`${progId}\\DefaultIcon`, "[SystemFolder]shell32.dll,3"),
    value(open, '"[WindowsFolder]explorer.exe" /idlist,%I,%L'),
    value(open, "{11DBB47C-A525-400B-9E80-A54615A090C0}", "DelegateExecute"),
    ...[".wmod", ".wpak"].flatMap((ext) => [
      value(ext, progId),
      value(`${ext}\\OpenWithProgids`, "", progId),
      value(`SystemFileAssociations\\${ext}\\CLSID`, clsid),
    ]),
  ].join("\n");
}

export function windowsInstallerSource(source: string, version: string): string {
  const components: string[] = [];
  const editorFile = id("F", "bin/whatever-editor.exe");
  function directory(path: string): string {
    const local = relative(source, path).replaceAll("\\", "/");
    const directories = readdirSync(path, { withFileTypes: true }).sort((a, b) =>
      a.name.localeCompare(b.name),
    );
    const children = directories
      .map((entry) => {
        const file = join(path, entry.name);
        const key = relative(source, file).replaceAll("\\", "/");
        if (entry.isSymbolicLink()) throw Error("Installer source must contain ordinary files");
        if (entry.isDirectory()) return directory(file);
        const component = id("C", key);
        components.push(`<ComponentRef Id="${component}"/>`);
        const fileId = id("F", key);
        const association = fileId === editorFile ? `
          <ProgId Id="WhateverEngine.Project" Description="Whatever Engine project">
            <Extension Id="wproject">
              <Verb Id="open" Command="Open with Whatever Editor" TargetFile="${editorFile}" Argument="&quot;%1&quot;"/>
            </Extension>
          </ProgId>
          <RegistryValue Root="HKLM" Key="Software\\Classes\\WhateverEngine.Project\\DefaultIcon" Type="string" Value="&quot;[#${editorFile}]&quot;,0"/>
          <RegistryValue Root="HKLM" Key="Software\\Classes\\.wproject\\OpenWithProgids" Name="WhateverEngine.Project" Type="string" Value=""/>` :
          key === "bin/whatever-explorer.dll" ? archiveAssociations(fileId) : "";
        return `<Component Id="${component}" Guid="*"><File Id="${fileId}" Source="${xml(file)}" KeyPath="yes"/>${association}</Component>`;
      })
      .join("\n");
    if (!local) return children;
    return `<Directory Id="${local === "bin" ? "BINFOLDER" : id("D", local)}" Name="${xml(basename(path))}">${children}</Directory>`;
  }
  const files = directory(source);
  return `<?xml version="1.0" encoding="utf-8"?>
<Wix xmlns="http://wixtoolset.org/schemas/v4/wxs" xmlns:ui="http://wixtoolset.org/schemas/v4/wxs/ui">
  <Package UpgradeCode="DD68297A-0F4C-4414-9234-89A516A6C194" Name="Whatever Editor" Manufacturer="Whatever Engine" Version="${xml(version)}" Language="1033" Scope="perMachine">
    <MajorUpgrade AllowSameVersionUpgrades="yes" Schedule="afterInstallInitialize" DowngradeErrorMessage="A newer Whatever Editor version is already installed."/>
    <!-- Replace the full private payload, even when an older editor bundled a newer VC runtime. -->
    <Property Id="REINSTALLMODE" Value="amus"/>
    <!-- The released 0.8.0 MSI registered distribution.json in the installation root. -->
    <Property Id="PREVIOUSEDITORFOLDER" Secure="yes"><ComponentSearch Id="FindEditorRoot" Guid="ABC239E0-8099-5C85-B710-2229AA3DA4DB" Type="file"/></Property>
    <SetProperty Id="INSTALLFOLDER" Value="[PREVIOUSEDITORFOLDER]" After="AppSearch" Sequence="both" Condition="PREVIOUSEDITORFOLDER AND NOT INSTALLFOLDER"/>
    <MediaTemplate EmbedCab="yes" CompressionLevel="high"/>
    <Icon Id="WhateverEditor.ico" SourceFile="${xml(resolve(import.meta.dir, "../editor/windows/editor.ico"))}"/>
    <Property Id="ARPPRODUCTICON" Value="WhateverEditor.ico"/>
    <StandardDirectory Id="ProgramFiles64Folder"><Directory Id="INSTALLFOLDER" Name="Whatever Editor">${files}</Directory></StandardDirectory>
    <DirectoryRef Id="BINFOLDER">
      <Component Id="RegisterPath" Guid="*">
        <RegistryValue Root="HKLM" Key="Software\\WhateverEngine\\Editor" Name="PathRegistered" Type="integer" Value="1" KeyPath="yes"/>
        <Environment Id="EditorPath" Name="PATH" Value="[BINFOLDER]" Action="set" Part="last" System="yes" Permanent="no"/>
      </Component>
    </DirectoryRef>
    <StandardDirectory Id="ProgramMenuFolder"><Directory Id="EditorMenu" Name="Whatever Engine">
      <Component Id="EditorShortcut" Guid="*">
        <Shortcut Id="StartEditor" Name="Whatever Editor" Target="[#${id("F", "bin/whatever-editor.exe")}]" WorkingDirectory="INSTALLFOLDER"/>
        <RemoveFolder Id="RemoveEditorMenu" On="uninstall"/>
        <RegistryValue Root="HKLM" Key="Software\\WhateverEngine\\Editor" Name="ShortcutInstalled" Type="integer" Value="1" KeyPath="yes"/>
      </Component>
    </Directory></StandardDirectory>
    <Feature Id="Editor" Title="Whatever Editor" Level="1">${components.join("\n")}<ComponentRef Id="RegisterPath"/><ComponentRef Id="EditorShortcut"/></Feature>
    <ui:WixUI Id="WixUI_InstallDir" InstallDirectory="INSTALLFOLDER"/>
    <WixVariable Id="WixUILicenseRtf" Value="$(var.LicenseRtf)"/>
  </Package>
</Wix>`;
}

export function packageInstaller(source: string, output?: string): string {
  if (process.platform === "darwin")
    throw Error("Use bun run package:editor on macOS to create the app and its ZIP.");
  const root = resolve(source);
  const info = JSON.parse(readFileSync(join(root, "distribution.json"), "utf8"));
  const version = checkVersions();
  const platform =
    process.platform === "win32" ? "windows" : "linux";
  const architecture = process.arch === "x64" ? "x86_64" : process.arch;
  if (
    info.version !== version ||
    info.platform !== platform ||
    info.architecture !== architecture ||
    info.format !== 2
  )
    throw Error("Installer source must be the matching portable distribution");
  const extension =
    process.platform === "win32" ? ".msi" : ".deb";
  const artifact = resolve(output ?? root + extension);
  if (existsSync(artifact)) throw Error("Installer destination already exists");
  mkdirSync(dirname(artifact), { recursive: true });
  const staging = mkdtempSync(join(tmpdir(), "whatever-installer-"));
  try {
    if (process.platform === "win32") {
      const sourceFile = join(staging, "editor.wxs");
      writeFileSync(sourceFile, windowsInstallerSource(root, version));
      const license = readFileSync(join(root, "LICENSE"), "utf8")
        .replaceAll("\\", "\\\\")
        .replaceAll("{", "\\{")
        .replaceAll("}", "\\}")
        .replaceAll("\n", "\\par\n");
      const rtf = join(staging, "license.rtf");
      writeFileSync(
        rtf,
        "{\\rtf1\\ansi\\deff0 {\\fonttbl {\\f0 Arial;}}\\f0\\fs18\n" + license + "}",
      );
      const args = [
        "build",
        sourceFile,
        "-arch",
        process.arch === "arm64" ? "arm64" : "x64",
        "-ext",
        process.env.WIX_UI_EXTENSION ?? "WixToolset.UI.wixext",
        "-d",
        "LicenseRtf=" + rtf,
        "-intermediateFolder",
        join(staging, "obj"),
        "-pdbtype",
        "none",
        "-out",
        artifact,
      ];
      if (process.env.WIX_DLL)
        run(process.env.WIX_DOTNET ?? "dotnet", [process.env.WIX_DLL, ...args]);
      else run("wix", args);
    } else {
      const tree = join(staging, "root");
      const installed = join(tree, "opt/whatever-editor");
      cpSync(root, installed, { recursive: true });
      mkdirSync(join(tree, "usr/bin"), { recursive: true });
      for (const command of ["whatever-editor", "wmod"])
        symlinkSync("/opt/whatever-editor/bin/" + command, join(tree, "usr/bin", command));
      mkdirSync(join(tree, "usr/share/applications"), { recursive: true });
      writeFileSync(
        join(tree, "usr/share/applications/whatever-editor.desktop"),
        "[Desktop Entry]\nType=Application\nName=Whatever Editor\nExec=/opt/whatever-editor/bin/whatever-editor %F\nTerminal=false\nCategories=Development;Game;\n",
      );
      mkdirSync(join(tree, "usr/share/doc/whatever-editor"), { recursive: true });
      copyFileSync(join(root, "LICENSE"), join(tree, "usr/share/doc/whatever-editor/copyright"));
      mkdirSync(join(tree, "DEBIAN"), { recursive: true });
      const size = Math.ceil(
        entries(root).reduce((sum, file) => sum + statSync(file).size, 0) / 1024,
      );
      writeFileSync(
        join(tree, "DEBIAN/control"),
        `Package: whatever-editor\nVersion: ${version}\nArchitecture: ${process.arch === "arm64" ? "arm64" : "amd64"}\nMaintainer: Whatever Engine contributors\nSection: devel\nPriority: optional\nInstalled-Size: ${size}\nDepends: libc6 (>= 2.39), libgl1, libegl1, libvulkan1\nHomepage: https://github.com/MesterMan03/Whatever\nDescription: Whatever Engine editor and development tools\n Includes the embedded scripting VM, player, command-line tools and SDK.\n`,
      );
      run("dpkg-deb", ["--build", "--root-owner-group", tree, artifact]);
      run("dpkg-deb", ["--info", artifact]);
    }
    console.log("Created " + artifact);
    return artifact;
  } catch (error) {
    if (existsSync(artifact)) rmSync(artifact);
    throw error;
  } finally {
    rmSync(staging, { recursive: true, force: true });
  }
}

if (import.meta.main) {
  const index = process.argv.indexOf("--source");
  if (index < 0 || !process.argv[index + 1])
    throw Error("Provide --source <portable editor directory>");
  const out = process.argv.indexOf("--output");
  packageInstaller(process.argv[index + 1], out < 0 ? undefined : process.argv[out + 1]);
}
