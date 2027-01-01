param(
    [Parameter(Mandatory=$true)][string]$Cli,
    [Parameter(Mandatory=$true)][string]$Project,
    [string]$PortableDll,
    [switch]$OpenText
)
$ErrorActionPreference = 'Stop'
# Check the registered folder through the desktop, or activate a local build
# directly for developer tests without changing any file associations.
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;

public static class ArchiveShell {
    [ComImport, Guid("000214E6-0000-0000-C000-000000000046"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IShellFolder {
        void ParseDisplayName(IntPtr hwnd, IntPtr context, [MarshalAs(UnmanagedType.LPWStr)] string name,
            IntPtr eaten, out IntPtr pidl, ref uint attributes);
        void EnumObjects();
        void BindToObject();
        void BindToStorage();
        void CompareIDs();
        void CreateViewObject();
        void GetAttributesOf();
        void GetUIObjectOf(IntPtr hwnd, uint count, ref IntPtr child, ref Guid iid, IntPtr reserved,
            [MarshalAs(UnmanagedType.IUnknown)] out object result);
    }
    [ComImport, Guid("000214E4-0000-0000-C000-000000000046"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IContextMenu {
        void QueryContextMenu();
        void InvokeCommand(ref InvokeInfo info);
        void GetCommandString(UIntPtr id, uint kind, IntPtr reserved, [Out, MarshalAs(UnmanagedType.LPWStr)] System.Text.StringBuilder text, uint capacity);
    }
    [StructLayout(LayoutKind.Sequential)]
    struct InvokeInfo {
        public int size, mask;
        public IntPtr hwnd, verb, parameters, directory;
        public int show, hotkey;
        public IntPtr icon;
    }
    [ComImport, Guid("000214FA-0000-0000-C000-000000000046"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IExtractIconW {
        void GetIconLocation(uint flags, [Out, MarshalAs(UnmanagedType.LPWStr)] System.Text.StringBuilder key,
            uint capacity, out int index, out uint attributes);
    }
    [ComImport, Guid("000214EA-0000-0000-C000-000000000046"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IPersistFolder {
        void GetClassID(out Guid clsid);
        void Initialize(IntPtr pidl);
    }
    [ComImport, Guid("00000001-0000-0000-C000-000000000046"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IClassFactory {
        void CreateInstance(IntPtr outer, ref Guid iid, out IPersistFolder folder);
    }
    [DllImport("whatever-explorer.dll", PreserveSig=false)]
    static extern void DllGetClassObject(ref Guid clsid, ref Guid iid, out IClassFactory factory);
    [DllImport("shell32.dll", CharSet=CharSet.Unicode, ExactSpelling=true, PreserveSig=false)]
    static extern void SHParseDisplayName(string name, IntPtr context, out IntPtr pidl, uint mask, out uint attributes);
    [DllImport("shell32.dll", PreserveSig=false)]
    static extern void SHBindToObject(IntPtr parent, IntPtr pidl, IntPtr context, ref Guid iid, out IShellFolder folder);

    [DllImport("user32.dll", CharSet=CharSet.Unicode)]
    static extern ushort RegisterClipboardFormat(string name);
    [DllImport("ole32.dll")]
    static extern void ReleaseStgMedium(ref System.Runtime.InteropServices.ComTypes.STGMEDIUM medium);

    // Check exactly what a paste target receives without replacing the user's clipboard.
    static void CheckCopy(IShellFolder folder, IntPtr child, string original) {
        Guid iid = typeof(System.Runtime.InteropServices.ComTypes.IDataObject).GUID;
        folder.GetUIObjectOf(IntPtr.Zero, 1, ref child, ref iid, IntPtr.Zero, out var selection);
        var data = (System.Runtime.InteropServices.ComTypes.IDataObject)selection;
        var fmt = new System.Runtime.InteropServices.ComTypes.FORMATETC {
            cfFormat = unchecked((short)RegisterClipboardFormat("FileContents")),
            dwAspect = System.Runtime.InteropServices.ComTypes.DVASPECT.DVASPECT_CONTENT,
            lindex = 0, tymed = System.Runtime.InteropServices.ComTypes.TYMED.TYMED_ISTREAM
        };
        data.GetData(ref fmt, out var medium);
        try {
            var stream = (System.Runtime.InteropServices.ComTypes.IStream)Marshal.GetObjectForIUnknown(medium.unionmember);
            stream.Stat(out var stat, 1);
            byte[] expected = System.IO.File.ReadAllBytes(original);
            if (stat.cbSize != expected.Length) throw new Exception("Wrong size for " + original);
            byte[] copy = new byte[expected.Length];
            stream.Read(copy, copy.Length, IntPtr.Zero);
            if (!System.Linq.Enumerable.SequenceEqual(copy, expected)) throw new Exception("Incorrect copy of " + original);
        } finally {
            ReleaseStgMedium(ref medium);
        }
    }

    public static void Check(string path, string entry, string original, bool portable, bool openText) {
        const uint Folder = 0x20000000, ReadOnly = 0x40000, CanCopy = 1, CanChange = 0x72;
        SHParseDisplayName(path, IntPtr.Zero, out var root, Folder, out var attrs);
        try {
            IShellFolder folder;
            if (portable) {
                Guid clsid = new Guid("1E058DF4-D9FF-44CD-8CB2-640C06761A63");
                Guid factoryId = typeof(IClassFactory).GUID, persistId = typeof(IPersistFolder).GUID;
                DllGetClassObject(ref clsid, ref factoryId, out var factory);
                factory.CreateInstance(IntPtr.Zero, ref persistId, out var persist);
                persist.Initialize(root);
                folder = (IShellFolder)persist;
            } else {
                if ((attrs & Folder) == 0) throw new Exception("Shell did not recognize folder " + path);
                Guid iid = typeof(IShellFolder).GUID;
                SHBindToObject(IntPtr.Zero, root, IntPtr.Zero, ref iid, out folder);
            }
            attrs = Folder | ReadOnly | CanCopy | CanChange;
            folder.ParseDisplayName(IntPtr.Zero, IntPtr.Zero, entry, IntPtr.Zero, out var child, ref attrs);
            try {
                if (attrs != (ReadOnly | CanCopy)) throw new Exception("Expected a read-only file " + entry);
                Guid menuId = typeof(IContextMenu).GUID, iconId = typeof(IExtractIconW).GUID;
                folder.GetUIObjectOf(IntPtr.Zero, 1, ref child, ref menuId, IntPtr.Zero, out var menu);
                folder.GetUIObjectOf(IntPtr.Zero, 1, ref child, ref iconId, IntPtr.Zero, out var icon);
                var value = new System.Text.StringBuilder(260);
                ((IExtractIconW)icon).GetIconLocation(0, value, 260, out var index, out var flags);
                if (!value.ToString().EndsWith(System.IO.Path.GetExtension(entry), StringComparison.OrdinalIgnoreCase))
                    throw new Exception("Missing type icon for " + entry);
                uint id = 0;
                foreach (string name in new[] {"open", "openwith", "openastext", "copy", "copyto"}) {
                    value.Clear();
                    ((IContextMenu)menu).GetCommandString((UIntPtr)id++, 4, IntPtr.Zero, value, 260);
                    if (value.ToString() != name) throw new Exception("Missing " + name + " for " + entry);
                }
                CheckCopy(folder, child, original);
                if (openText) {
                    var info = new InvokeInfo { size = Marshal.SizeOf(typeof(InvokeInfo)), verb = (IntPtr)2, show = 1 };
                    ((IContextMenu)menu).InvokeCommand(ref info);
                }
            } finally {
                Marshal.FreeCoTaskMem(child);
            }
        } finally {
            Marshal.FreeCoTaskMem(root);
        }
    }
}
'@
if ($PortableDll) {
    [void][Runtime.InteropServices.NativeLibrary]::Load((Resolve-Path $PortableDll).Path)
}
$work = [IO.Directory]::CreateTempSubdirectory('Whatever Explorer ').FullName
try {
    $mod = Join-Path $work 'Sample mod.wmod'
    $content = Join-Path $work 'Packed project'
    & $Cli mod build (Join-Path $PSScriptRoot '../games/coinwatch_prism') --output $mod
    if ($LASTEXITCODE) { throw 'Could not build sample mod' }
    & $Cli pak pack $Project --output $content
    if ($LASTEXITCODE) { throw 'Could not pack sample project' }
    [ArchiveShell]::Check($mod, 'mod.toml', (Join-Path $PSScriptRoot '../games/coinwatch_prism/mod.toml'), [bool]$PortableDll, $false)
    $start = [DateTime]::UtcNow
    [ArchiveShell]::Check((Join-Path $content 'packs/scripts.wpak'), 'core\scripts\index.ts', (Join-Path $Project 'mods/core/scripts/index.ts'), [bool]$PortableDll, [bool]$OpenText)
    # Optional interactive smoke test. Keep the CLI host alive for the Shell worker.
    if ($OpenText) {
        $views = Join-Path ([IO.Path]::GetTempPath()) 'Whatever Archive Views'
        $expected = (Get-FileHash -LiteralPath (Join-Path $Project 'mods/core/scripts/index.ts')).Hash
        do {
            Start-Sleep -Milliseconds 250
            $copy = Get-ChildItem -Path "$views/*/index.ts.txt" -File -ErrorAction SilentlyContinue |
                Where-Object { $_.IsReadOnly -and $_.CreationTimeUtc -ge $start } | Select-Object -First 1
        } until ($copy -or [DateTime]::UtcNow -gt $start.AddSeconds(15))
        if (!$copy -or (Get-FileHash -LiteralPath $copy.FullName).Hash -ne $expected) {
            throw 'Open as text did not produce the expected read-only source'
        }
        Start-Sleep -Seconds 2
        Write-Output "Verified read-only preview $($copy.FullName)"
    }
} finally {
    Remove-Item -LiteralPath $work -Recurse -Force
}
