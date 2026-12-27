// Apache-2.0. Both programs can only manage the compiled payload names,
// their own two shortcuts and one per-user uninstall registration.
using Microsoft.Win32;
using System;
using System.Collections.Generic;
using System.IO;
using System.Runtime.InteropServices;
using System.Runtime.InteropServices.ComTypes;
using System.Security.AccessControl;
using System.Security.Cryptography;
using System.Security.Principal;
using System.Threading;
using System.Text;

// Explicitly request IShellLinkW. The file name, description and target
// may be Chinese on a system configured with a different ANSI code page.
internal static class Shortcut
{
    [ComImport, Guid("00021401-0000-0000-C000-000000000046")]
    class ShellLink { }

    [ComImport, Guid("000214F9-0000-0000-C000-000000000046"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IShellLinkW
    {
        void GetPath([Out, MarshalAs(UnmanagedType.LPWStr)] StringBuilder value, int size, IntPtr data, uint flags);
        void GetIDList(out IntPtr id);
        void SetIDList(IntPtr id);
        void GetDescription([Out, MarshalAs(UnmanagedType.LPWStr)] StringBuilder value, int size);
        void SetDescription([MarshalAs(UnmanagedType.LPWStr)] string value);
        void GetWorkingDirectory([Out, MarshalAs(UnmanagedType.LPWStr)] StringBuilder value, int size);
        void SetWorkingDirectory([MarshalAs(UnmanagedType.LPWStr)] string value);
        void GetArguments([Out, MarshalAs(UnmanagedType.LPWStr)] StringBuilder value, int size);
        void SetArguments([MarshalAs(UnmanagedType.LPWStr)] string value);
        void GetHotkey(out ushort hotkey);
        void SetHotkey(ushort hotkey);
        void GetShowCmd(out int show);
        void SetShowCmd(int show);
        void GetIconLocation([Out, MarshalAs(UnmanagedType.LPWStr)] StringBuilder value, int size, out int index);
        void SetIconLocation([MarshalAs(UnmanagedType.LPWStr)] string value, int index);
        void SetRelativePath([MarshalAs(UnmanagedType.LPWStr)] string value, uint reserved);
        void Resolve(IntPtr window, uint flags);
        void SetPath([MarshalAs(UnmanagedType.LPWStr)] string value);
    }

    internal static void Save(string link, string folder)
    {
        var shell = (IShellLinkW)new ShellLink();
        try {
            shell.SetPath(Path.Combine(folder, Installation.DesktopExe));
            shell.SetWorkingDirectory(folder);
            shell.SetDescription("本地 CSV 对账与差异审阅");
            ((IPersistFile)shell).Save(link, true);
        } finally { Marshal.FinalReleaseComObject(shell); }
        if (!Matches(link, folder)) throw new IOException("无法核对快捷方式的目标位置。");
    }

    internal static bool Matches(string link, string folder)
    {
        var shell = (IShellLinkW)new ShellLink();
        try {
            ((IPersistFile)shell).Load(link, 0);
            var target = new StringBuilder(260);
            var args = new StringBuilder(32768);
            shell.GetPath(target, target.Capacity, IntPtr.Zero, 4); // SLGP_RAWPATH, never Resolve.
            shell.GetArguments(args, args.Capacity);
            return args.Length == 0 && String.Equals(target.ToString(), Path.Combine(folder, Installation.DesktopExe),
                                                   StringComparison.OrdinalIgnoreCase);
        } finally { Marshal.FinalReleaseComObject(shell); }
    }
}

internal sealed class Installation
{
    internal const string Title = "行鉴 RowLens";
    internal const string DesktopExe = "rowlens-desktop.exe";
    internal const string Uninstaller = "RowLens-Uninstall.exe";
    const string Key = @"Software\Microsoft\Windows\CurrentVersion\Uninstall\RowLens";
    const string Id = "RowLens.Local.1";
    internal readonly string Location;
    internal readonly string Version;
    internal readonly bool Desktop;
    internal readonly string Inventory;
    internal readonly Dictionary<string, string> Hashes;

    internal Installation(string folder, string version, bool desktop, string inventory)
    {
        Location = folder;
        Version = version;
        Desktop = desktop;
        Inventory = inventory;
        Hashes = Parse(inventory);
    }

    internal static Dictionary<string, string> Parse(string inventory)
    {
        var result = new Dictionary<string, string>(StringComparer.Ordinal);
        foreach (var item in inventory.Split(';')) {
            var pair = item.Split('=');
            if (pair.Length != 2 || pair[1].Length != 64) throw new IOException("安装清单无效。");
            result.Add(pair[0], pair[1]);
        }
        return result;
    }

    internal static Installation Current()
    {
        using (var key = Registry.CurrentUser.OpenSubKey(Key)) {
            if (key == null) return null;
            if (!Id.Equals(key.GetValue("RowLensOwner")))
                throw new IOException("同名卸载信息属于其他程序，已停止。");
            var current = new Installation((string)key.GetValue("InstallLocation"),
                (string)key.GetValue("DisplayVersion"), (int)key.GetValue("Desktop") == 1,
                (string)key.GetValue("Inventory"));
            var names = Parse(Package.Inventory);
            names[Uninstaller] = "";
            if (current.Hashes.Count != names.Count) throw new IOException("安装清单与当前版本不匹配。");
            foreach (string name in names.Keys)
                if (!current.Hashes.ContainsKey(name)) throw new IOException("安装清单缺少文件。");
            return current;
        }
    }

    internal static Mutex Exclusive()
    {
        bool created;
        var mutex = new Mutex(true, @"Local\RowLens.Setup." + WindowsIdentity.GetCurrent().User.Value, out created);
        if (created) return mutex;
        mutex.Dispose();
        throw new IOException("另一项行鉴安装或卸载正在进行，请稍后重试。");
    }

    internal static void Register(Installation state)
    {
        if (state == null) {
            using (var key = Registry.CurrentUser.OpenSubKey(Key)) {
                if (key == null) return;
                if (!Id.Equals(key.GetValue("RowLensOwner"))) throw new IOException("无法核对卸载登记。");
            }
            Registry.CurrentUser.DeleteSubKey(Key);
            return;
        }
        using (var key = Registry.CurrentUser.CreateSubKey(Key)) {
            key.SetValue("RowLensOwner", Id);
            key.SetValue("DisplayName", Title);
            key.SetValue("Publisher", "RowLens");
            key.SetValue("DisplayVersion", state.Version);
            key.SetValue("DisplayIcon", "\"" + Path.Combine(state.Location, DesktopExe) + "\",0");
            key.SetValue("InstallLocation", state.Location);
            var command = "\"" + Path.Combine(state.Location, Uninstaller) + "\"";
            key.SetValue("UninstallString", command);
            key.SetValue("QuietUninstallString", command + " --quiet");
            key.SetValue("NoRepair", 1);
            key.SetValue("NoModify", 1);
            key.SetValue("Desktop", state.Desktop ? 1 : 0);
            key.SetValue("Inventory", state.Inventory);
        }
    }

    internal static string Hash(string path)
    {
        using (var stream = File.OpenRead(path)) return Hash(stream);
    }

    internal static string Hash(Stream stream)
    {
        using (var sha = SHA256.Create()) return BitConverter.ToString(sha.ComputeHash(stream)).Replace("-", "");
    }

    internal static void CheckParents(DirectoryInfo folder)
    {
        for (var part = folder; part != null; part = part.Parent)
            if ((part.Attributes & FileAttributes.ReparsePoint) != 0)
                throw new IOException("此路径含链接或重定向，请选择普通本地文件夹。");
    }

    internal static string CheckFolder(string input)
    {
        var candidate = input.Trim().Replace('/', '\\');
        if (candidate.Length < 4 || candidate[1] != ':' || candidate[2] != '\\' ||
            candidate.IndexOfAny(new[] { '"', '*', '?', '\n', '\r' }) >= 0)
            throw new IOException("请输入完整的本机文件夹路径。");
        string path = Path.GetFullPath(candidate).TrimEnd('\\');
        string profile = Environment.GetFolderPath(Environment.SpecialFolder.UserProfile);
        string local = Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData);
        string drive = Path.GetPathRoot(path);
        if (drive.Length != 3 || new DriveInfo(drive).DriveType != DriveType.Fixed ||
            path.Length > 188 || path.Length <= drive.Length || String.IsNullOrEmpty(profile) || String.IsNullOrEmpty(local))
            throw new IOException("请在本机固定磁盘中选择较短的专用文件夹。");
        if (Under(Path.Combine(local, "Temp"), path))
            throw new IOException("请选择独立的安装文件夹，不要包含账户临时目录。");
        foreach (var special in new[] { Environment.SpecialFolder.Windows, Environment.SpecialFolder.ProgramFiles,
                Environment.SpecialFolder.ProgramFilesX86, Environment.SpecialFolder.CommonApplicationData }) {
            if (Under(path, Environment.GetFolderPath(special)))
                throw new IOException("这是系统目录。请改用默认目录或你自己的文件夹。");
        }
        var ancestor = new DirectoryInfo(path);
        while (ancestor != null && !ancestor.Exists) {
            if (File.Exists(ancestor.FullName)) throw new IOException("此路径包含同名文件，请更换目录。");
            ancestor = ancestor.Parent;
        }
        if (ancestor == null) throw new IOException("找不到可用的上级文件夹。");
        CheckParents(ancestor);
        if (!Under(path, profile) && !Under(path, local)) {
            var profiles = Directory.GetParent(profile);
            var owner = ancestor.GetAccessControl(AccessControlSections.Owner).GetOwner(typeof(SecurityIdentifier));
            if ((profiles != null && Under(path, profiles.FullName)) ||
                !owner.Equals(WindowsIdentity.GetCurrent().User))
                throw new IOException("请先创建自己的文件夹，再选中它。也可使用当前用户的默认目录。");
        }
        string probe = Path.Combine(ancestor.FullName, Guid.NewGuid().ToString("N") + ".test");
        using (var file = new FileStream(probe, FileMode.CreateNew, FileAccess.Write, FileShare.None, 1,
                                         FileOptions.DeleteOnClose)) {
            file.WriteByte(1);
            file.Flush(true);
        }
        return path;
    }

    static bool Under(string path, string parent)
    {
        if (String.IsNullOrEmpty(parent)) return false;
        string root = parent.TrimEnd('\\');
        return path.Equals(root, StringComparison.OrdinalIgnoreCase)
            || path.StartsWith(root + "\\", StringComparison.OrdinalIgnoreCase);
    }

    internal static string CheckLink(bool desktop, Installation state)
    {
        var folder = desktop ? Environment.SpecialFolder.DesktopDirectory : Environment.SpecialFolder.Programs;
        string parent = Environment.GetFolderPath(folder, Environment.SpecialFolderOption.DoNotVerify);
        if (String.IsNullOrEmpty(parent))
            throw new IOException("无法取得当前用户的快捷方式目录。");
        var ancestor = new DirectoryInfo(parent);
        while (ancestor != null && !ancestor.Exists) ancestor = ancestor.Parent;
        if (ancestor == null) throw new IOException("找不到快捷方式目录。");
        CheckParents(ancestor);
        var link = Path.Combine(parent, Title + ".lnk");
        if (!File.Exists(link) && !Directory.Exists(link)) return link;
        if (state != null && (!desktop || state.Desktop) && File.Exists(link) &&
            (File.GetAttributes(link) & FileAttributes.ReparsePoint) == 0 && Shortcut.Matches(link, state.Location))
            return link;
        throw new IOException("同名快捷方式已存在或被改动，请将它重命名后再继续。");
    }

    internal static void CheckFile(string folder, string name, Installation state)
    {
        string path = Path.Combine(folder, name);
        if (!File.Exists(path) && !Directory.Exists(path)) return;
        if (state == null || !File.Exists(path) ||
            (File.GetAttributes(path) & (FileAttributes.ReparsePoint | FileAttributes.ReadOnly)) != 0 ||
            Hash(path) != state.Hashes[name])
            throw new IOException("发现同名文件或文件已修改。请先移出 " + name + "。");
    }
}

// Stage and back up beside each destination so every move stays on the
// same volume. Never enumerate or recursively remove the selected folder.
internal sealed class Changes : IDisposable
{
    readonly Installation original;
    readonly List<string> temporary = new List<string>();
    readonly List<string> published = new List<string>();
    readonly Dictionary<string, string> backups = new Dictionary<string, string>();
    bool registered;
    internal bool Committed;

    internal Changes(Installation previous) { original = previous; }

    internal string Temporary(string folder, string suffix)
    {
        string file = Path.Combine(folder, ".RowLens-" + Guid.NewGuid().ToString("N") + suffix);
        using (new FileStream(file, FileMode.CreateNew, FileAccess.Write, FileShare.None)) { }
        temporary.Add(file);
        return file;
    }

    internal void Replace(string target, string source)
    {
        if (File.Exists(target)) {
            var backup = target + "." + Guid.NewGuid().ToString("N") + ".bak";
            File.Move(target, backup);
            backups.Add(target, backup);
        }
        if (source != null) {
            File.Move(source, target);
            temporary.Remove(source);
            published.Add(target);
        }
    }

    internal void Link(bool desktop, Installation next)
    {
        string target = Installation.CheckLink(desktop, original);
        if (next == null || (desktop && !next.Desktop)) {
            Replace(target, null);
            return;
        }
        string folder = Path.GetDirectoryName(target);
        Installation.CheckParents(Directory.CreateDirectory(folder));
        string source = Temporary(folder, ".lnk");
        Shortcut.Save(source, next.Location);
        Replace(target, source);
        if (!Shortcut.Matches(target, next.Location)) throw new IOException("请检查快捷方式的目标位置。");
    }

    internal void Register(Installation next)
    {
        registered = true;
        Installation.Register(next);
    }

    public void Dispose()
    {
        if (Committed) {
            foreach (string path in backups.Values) File.Delete(path);
        } else {
            foreach (string path in published) File.Delete(path);
            foreach (var backup in backups) File.Move(backup.Value, backup.Key);
            if (registered) Installation.Register(original);
        }
        foreach (string path in temporary) File.Delete(path);
    }
}
