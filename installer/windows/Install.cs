// Licensed under Apache-2.0. Only this process changes its scratch directory.
using Microsoft.Win32;
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Security.AccessControl;
using System.Security.Cryptography;
using System.Security.Principal;
using System.Threading;

internal sealed class Install
{
    internal const string DesktopExe = "rowlens-desktop.exe";
    internal const string Title = "行鉴 RowLens";
    const string Key = @"Software\RowLens\Installation";
    static readonly string Local = Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData);
    internal static readonly string DefaultPath = Path.Combine(Local, "Programs", "RowLens");
    internal readonly string PreviousPath;
    internal readonly bool HadDesktop;
    internal readonly string PreviousVersion;
    readonly Dictionary<string, string> previous = new Dictionary<string, string>();

    [DllImport("msi.dll", CharSet = CharSet.Unicode)]
    static extern int MsiQueryProductState(string product);
    [DllImport("msi.dll", CharSet = CharSet.Unicode)]
    static extern uint MsiInstallProduct(string package, string properties);
    [DllImport("msi.dll")]
    static extern int MsiSetInternalUI(int level, IntPtr owner);
    [UnmanagedFunctionPointer(CallingConvention.Winapi, CharSet = CharSet.Unicode)]
    delegate int InstallerEvent(IntPtr context, uint message, string record);
    [DllImport("msi.dll", CharSet = CharSet.Unicode)]
    static extern IntPtr MsiSetExternalUI(InstallerEvent callback, uint filter, IntPtr context);

    internal Install()
    {
        if (String.IsNullOrEmpty(Local))
            throw new IOException("无法取得当前用户的本地目录。");
        using (var key = Registry.CurrentUser.OpenSubKey(Key)) {
            if (key == null) return;
            string product = key.GetValue("Product") as string;
            if (product == null || !product.StartsWith("{A0AADAE8-1E72-47C9-9200-", StringComparison.OrdinalIgnoreCase)
                || MsiQueryProductState(product) != 5) return;
            PreviousPath = (key.GetValue("Location", "") as string ?? "").TrimEnd('\\');
            PreviousVersion = key.GetValue("Version") as string;
            HadDesktop = (string)key.GetValue("Desktop", "0") == "1";
            foreach (var item in ((string)key.GetValue("Inventory", "")).Split(';')) {
                var pair = item.Split('=');
                if (pair.Length == 2) previous[pair[0]] = pair[1];
            }
        }
    }

    static bool Under(string path, string parent)
    {
        if (String.IsNullOrEmpty(parent)) return false;
        string root = parent.TrimEnd('\\');
        return path.Equals(root, StringComparison.OrdinalIgnoreCase)
            || path.StartsWith(root + "\\", StringComparison.OrdinalIgnoreCase);
    }

    static string Hash(Stream stream)
    {
        using (var sha = SHA256.Create()) return BitConverter.ToString(sha.ComputeHash(stream)).Replace("-", "");
    }

    static void CheckWritable(string folder)
    {
        // Probe the nearest existing parent without touching any named file.
        string probe = Path.Combine(folder, "RowLens-" + Guid.NewGuid().ToString("N") + ".test");
        using (var file = new FileStream(probe, FileMode.CreateNew, FileAccess.Write, FileShare.None, 1,
                                         FileOptions.DeleteOnClose)) {
            file.WriteByte(1);
            file.Flush(true);
        }
    }

    static void CheckFolder(string path)
    {
        string profile = Environment.GetFolderPath(Environment.SpecialFolder.UserProfile);
        string drive = Path.GetPathRoot(path);
        if (drive.Length != 3 || new DriveInfo(drive).DriveType != DriveType.Fixed ||
            path.Length > 188 || path.Length <= drive.Length)
            throw new IOException("请在本机固定磁盘中选择较短的专用文件夹。");
        foreach (var folder in new[] { Environment.SpecialFolder.Windows, Environment.SpecialFolder.ProgramFiles,
                Environment.SpecialFolder.ProgramFilesX86, Environment.SpecialFolder.CommonApplicationData }) {
            if (Under(path, Environment.GetFolderPath(folder)))
                throw new IOException("这是系统目录。请改用默认目录或你自己的文件夹。");
        }
        var ancestor = new DirectoryInfo(path);
        while (ancestor != null && !ancestor.Exists) {
            if (File.Exists(ancestor.FullName)) throw new IOException("此路径包含同名文件，请更换目录。");
            ancestor = ancestor.Parent;
        }
        if (ancestor == null) throw new IOException("找不到可用的上级文件夹。");
        for (var part = ancestor; part != null; part = part.Parent)
            if ((part.Attributes & FileAttributes.ReparsePoint) != 0)
                throw new IOException("此路径含链接或重定向，请选择普通本地文件夹。");
        if (!Under(path, profile) && !Under(path, Local)) {
            var profiles = Directory.GetParent(profile);
            var owner = ancestor.GetAccessControl(AccessControlSections.Owner).GetOwner(typeof(SecurityIdentifier));
            if ((profiles != null && Under(path, profiles.FullName)) ||
                !owner.Equals(WindowsIdentity.GetCurrent().User))
                throw new IOException("请先创建自己的文件夹，再选中它。也可使用当前用户的默认目录。");
        }
        CheckWritable(ancestor.FullName);
    }

    internal string Validate(string input, bool desktop)
    {
        Version existing;
        if (Version.TryParse(PreviousVersion, out existing) && existing > new Version(Package.Version))
            throw new IOException("此账户已安装较新版本，请使用最新安装包。");
        var candidate = input.Trim().Replace('/', '\\');
        if (candidate.Length < 4 || candidate[1] != ':' || candidate[2] != '\\' ||
            candidate.IndexOfAny(new[] { '"', '*', '?', '\n', '\r' }) >= 0)
            throw new IOException("请输入完整的本机文件夹路径。");
        string target = Path.GetFullPath(candidate).TrimEnd('\\');
        CheckFolder(target);
        if (PreviousPath != null && !target.Equals(PreviousPath, StringComparison.OrdinalIgnoreCase))
            throw new IOException("更新时请保留原位置。若要迁移，请先在“已安装的应用”中卸载行鉴。");
        foreach (string item in Package.Inventory.Split(';')) {
            string name = item.Split('=')[0];
            string path = Path.Combine(target, name);
            if (!File.Exists(path) && !Directory.Exists(path)) continue;
            string expected;
            if (!File.Exists(path) || !previous.TryGetValue(name, out expected) ||
                (File.GetAttributes(path) & FileAttributes.ReparsePoint) != 0)
                throw new IOException("发现同名文件 " + name + "。请另选空目录，原文件会保留。");
            using (var file = File.OpenRead(path)) {
                if (Hash(file) != expected)
                    throw new IOException(name + " 已被修改。请先将它移出安装目录。");
            }
        }
        CheckShortcut(Environment.SpecialFolder.Programs, PreviousPath != null);
        if (desktop || HadDesktop) CheckShortcut(Environment.SpecialFolder.DesktopDirectory, HadDesktop);
        return target;
    }

    void CheckShortcut(Environment.SpecialFolder folder, bool owned)
    {
        string path = Environment.GetFolderPath(folder, Environment.SpecialFolderOption.DoNotVerify);
        if (String.IsNullOrEmpty(path)) throw new IOException("无法取得当前用户的快捷方式目录。");
        var link = Path.Combine(path, Title + ".lnk");
        if (!File.Exists(link) && !Directory.Exists(link)) return;
        if (owned && PreviousPath != null && File.Exists(link) &&
            (File.GetAttributes(link) & FileAttributes.ReparsePoint) == 0) {
            // Open the existing link with the shell. Never save or follow it.
            dynamic shell = Activator.CreateInstance(Type.GetTypeFromProgID("WScript.Shell", true));
            dynamic shortcut = shell.CreateShortcut(link);
            if (String.Equals((string)shortcut.TargetPath, Path.Combine(PreviousPath, DesktopExe),
                              StringComparison.OrdinalIgnoreCase) && String.IsNullOrEmpty((string)shortcut.Arguments))
                return;
        }
        throw new IOException("同名快捷方式已存在或被改动，请将它重命名后再安装。");
    }

    internal static Process OpenDesktop(string location)
    {
        var exe = Path.Combine(location, DesktopExe);
        // Bind the completion button to the installed payload, even if the
        // wizard was left open while someone replaced the file.
        using (var file = File.OpenRead(exe)) {
            if ((File.GetAttributes(exe) & FileAttributes.ReparsePoint) != 0 ||
                Array.IndexOf(Package.Inventory.Split(';'), DesktopExe + "=" + Hash(file)) < 0)
                throw new IOException("安装后的程序与安装包不一致。");
            return Process.Start(new ProcessStartInfo(exe) {
                WorkingDirectory = location, UseShellExecute = false
            });
        }
    }

    static uint Apply(string image, string location, bool desktop, CancellationToken stop)
    {
        string properties = "REBOOT=ReallySuppress INSTALLDIR=\"" + location +
            "\" ROWLENSDESKTOP=" + (desktop ? "1" : "0");
        if (MsiQueryProductState(Package.Product) == 5)
            properties += " REINSTALL=ALL REINSTALLMODE=vomus";
        // MSI sends progress requests both during preparation and execution.
        // IDCANCEL lets Windows Installer unwind the transaction itself.
        InstallerEvent progress = (context, message, data) => stop.IsCancellationRequested ? 2 : 0;
        int original = MsiSetInternalUI(2, IntPtr.Zero);
        MsiSetExternalUI(progress, 0x400, IntPtr.Zero);
        try {
            return MsiInstallProduct(image, properties);
        } finally {
            MsiSetExternalUI(null, 0, IntPtr.Zero);
            MsiSetInternalUI(original, IntPtr.Zero);
            GC.KeepAlive(progress);
        }
    }

    internal int Run(string folder, bool desktop, CancellationToken stop, Action<string> stage)
    {
        string location = Validate(folder, desktop);
        string session = Path.Combine(Local, "RowLens-Setup-" + Guid.NewGuid().ToString("N"));
        string image = Path.Combine(session, "RowLens.msi");
        string oldTmp = Environment.GetEnvironmentVariable("TMP");
        string oldTemp = Environment.GetEnvironmentVariable("TEMP");
        bool created = false;
        Directory.CreateDirectory(session);
        try {
            stage("正在校验安装文件");
            using (var data = Assembly.GetExecutingAssembly().GetManifestResourceStream("RowLens.msi"))
            using (var output = new FileStream(image, FileMode.CreateNew, FileAccess.Write, FileShare.None)) {
                created = true;
                data.CopyTo(output);
                output.Flush(true);
            }
            using (var file = File.OpenRead(image)) {
                if (Hash(file) != Package.Hash) throw new IOException("安装包校验失败，请重新下载。");
                if (stop.IsCancellationRequested) return 1602;
                Environment.SetEnvironmentVariable("TMP", session);
                Environment.SetEnvironmentVariable("TEMP", session);
                stage("正在安装行鉴并创建快捷方式");
                return (int)Apply(image, location, desktop, stop);
            }
        } finally {
            Environment.SetEnvironmentVariable("TMP", oldTmp);
            Environment.SetEnvironmentVariable("TEMP", oldTemp);
            try {
                if (created) File.Delete(image);
                Directory.Delete(session, false);
            } catch (IOException) { /* Never remove unexpected files. */ }
        }
    }
}
