// Apache-2.0. No system installer service or environment changes.
using System;
using System.Diagnostics;
using System.IO;
using System.IO.Compression;
using System.Reflection;
using System.Threading;

internal sealed class Install
{
    internal const string Title = Installation.Title;
    internal static readonly string DefaultPath =
        Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "Programs", "RowLens");
    readonly Installation previous = Installation.Current();
    internal string PreviousPath { get { return previous == null ? null : previous.Location; } }
    internal bool HadDesktop { get { return previous != null && previous.Desktop; } }

    internal string Validate(string input, bool desktop)
    {
        string folder = Installation.CheckFolder(input);
        if (previous != null) {
            if (new Version(previous.Version) > new Version(Package.Version))
                throw new IOException("此账户已安装较新版本，请使用最新安装包。");
            if (!folder.Equals(PreviousPath, StringComparison.OrdinalIgnoreCase))
                throw new IOException("更新时请保留原位置。若要迁移，请先在“已安装的应用”中卸载行鉴。");
        }
        foreach (string name in Installation.Parse(Package.Inventory).Keys)
            Installation.CheckFile(folder, name, previous);
        Installation.CheckLink(false, previous);
        if (desktop || HadDesktop) Installation.CheckLink(true, previous);
        return folder;
    }

    internal static Process OpenDesktop(string location)
    {
        var exe = Path.Combine(location, Installation.DesktopExe);
        using (var file = File.OpenRead(exe)) {
            if ((File.GetAttributes(exe) & FileAttributes.ReparsePoint) != 0 ||
                Installation.Parse(Package.Inventory)[Installation.DesktopExe] != Installation.Hash(file))
                throw new IOException("安装后的程序与安装包不一致。");
            return Process.Start(new ProcessStartInfo(exe) {
                WorkingDirectory = location, UseShellExecute = false
            });
        }
    }

    internal int Run(string folder, bool desktop, CancellationToken stop, Action<string> stage)
    {
        using (Installation.Exclusive()) {
            var current = Installation.Current();
            if ((current == null) != (previous == null) ||
                (current != null && (current.Location != PreviousPath || current.Inventory != previous.Inventory ||
                 current.Desktop != HadDesktop)))
                throw new IOException("已安装的版本发生变化，请重新打开安装包。");
            string location = Validate(folder, desktop);
            var next = new Installation(location, Package.Version, desktop, Package.Inventory);
            bool created = !Directory.Exists(location);
            Directory.CreateDirectory(location);
            try {
                Installation.CheckParents(new DirectoryInfo(location));
                using (var transaction = new Changes(previous))
                using (var data = Assembly.GetExecutingAssembly().GetManifestResourceStream("RowLens.zip"))
                using (var archive = new ZipArchive(data, ZipArchiveMode.Read)) {
                    if (archive.Entries.Count != next.Hashes.Count) throw new IOException("安装包文件数不符。");
                    int done = 0;
                    foreach (var item in next.Hashes) {
                        if (stop.IsCancellationRequested) return 1602;
                        stage("正在校验并安装文件    " + (++done) + " / " + next.Hashes.Count);
                        // Only the build-time allowlist supplies destination names.
                        var entry = archive.GetEntry(item.Key);
                        if (entry == null) throw new IOException("安装文件缺失，请重新下载安装包。");
                        var file = transaction.Temporary(location, ".tmp");
                        using (var input = entry.Open())
                        using (var output = File.Open(file, FileMode.Truncate, FileAccess.Write, FileShare.None)) {
                            input.CopyTo(output);
                            output.Flush(true);
                        }
                        if (Installation.Hash(file) != item.Value) throw new IOException("安装包校验失败，请重新下载。");
                        Installation.CheckFile(location, item.Key, previous);
                        transaction.Replace(Path.Combine(location, item.Key), file);
                    }
                    stage("正在创建快捷方式");
                    transaction.Link(false, next);
                    if (desktop || HadDesktop) transaction.Link(true, next);
                    if (stop.IsCancellationRequested) return 1602;
                    transaction.Register(next);
                    transaction.Committed = true;
                    return 0;
                }
            } finally {
                if (created) {
                    try { Directory.Delete(location, false); }
                    catch (IOException) { /* Only an empty directory can be removed. */ }
                }
            }
        }
    }
}
