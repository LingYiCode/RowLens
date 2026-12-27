// Apache-2.0. The registered entry point accepts no file or directory arguments.
using System;
using System.Diagnostics;
using System.IO;
using System.Reflection;
using System.Threading;
using System.Windows.Forms;

internal static class Uninstall
{
    const string Prefix = "RowLens-Uninstall-";
    const string EventPrefix = @"Local\RowLens.Uninstall.";
    static readonly string Self = Assembly.GetExecutingAssembly().Location;

    static string TempRoot()
    {
        string local = Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData);
        if (String.IsNullOrEmpty(local)) throw new IOException("无法取得当前用户的临时目录。");
        Installation.CheckParents(new DirectoryInfo(local));
        string temp = Path.Combine(local, "Temp");
        Installation.CheckParents(Directory.CreateDirectory(temp));
        return temp;
    }

    static Installation Verified(string original)
    {
        var state = Installation.Current();
        if (state == null || !String.Equals(original, Path.Combine(state.Location, Installation.Uninstaller),
                                             StringComparison.OrdinalIgnoreCase) ||
            !String.Equals(Installation.CheckFolder(state.Location), state.Location, StringComparison.OrdinalIgnoreCase) ||
            state.Version != Package.Version ||
            state.Inventory != Package.Inventory + ";" + Installation.Uninstaller + "=" + Installation.Hash(Self))
            throw new IOException("无法核对安装位置或版本。请从“已安装的应用”打开行鉴卸载程序。");
        foreach (string name in state.Hashes.Keys) Installation.CheckFile(state.Location, name, state);
        return state;
    }

    static bool IsTest()
    {
        return Environment.GetEnvironmentVariable("ROWLENS_TEST_UNINSTALL_RESULT") == "1";
    }

    // Windows keeps a running image open. Hand off to an identical, verified
    // copy in the user's own Temp directory. Its small executable is left to
    // Windows' normal temporary-file lifecycle, never deleted while running.
    static void HandOff(bool quiet)
    {
        using (Installation.Exclusive()) {
            var state = Verified(Self);
            string id = Guid.NewGuid().ToString("N");
            string folder = Path.Combine(TempRoot(), Prefix + id);
            if (folder.StartsWith(state.Location + "\\", StringComparison.OrdinalIgnoreCase))
                throw new IOException("卸载工作目录不能位于安装目录内。");
            Installation.CheckParents(Directory.CreateDirectory(folder));
            string copy = Path.Combine(folder, Installation.Uninstaller);
            File.Copy(Self, copy, false);
            using (var file = File.OpenRead(copy))
            using (var ready = new EventWaitHandle(false, EventResetMode.ManualReset, EventPrefix + id)) {
                if (Installation.Hash(file) != state.Hashes[Installation.Uninstaller])
                    throw new IOException("无法验证卸载工作副本。");
                var start = new ProcessStartInfo(copy) {
                    UseShellExecute = false, WorkingDirectory = folder,
                    Arguments = (quiet ? "--worker-quiet " : "--worker ") + Process.GetCurrentProcess().Id
                };
                using (var worker = Process.Start(start)) {
                    if (!ready.WaitOne(15000) || worker.HasExited)
                        throw new IOException("无法启动卸载工作副本。请检查当前用户的临时目录。");
                    if (quiet && IsTest()) Console.Error.WriteLine("RowLens worker " + id);
                }
            }
        }
    }

    static void Remove(int parentId, ref string testFolder, ref string stage)
    {
        string folder = Path.GetDirectoryName(Self);
        string name = Path.GetFileName(folder);
        Guid session;
        if (!name.StartsWith(Prefix, StringComparison.Ordinal) ||
            !Guid.TryParseExact(name.Substring(Prefix.Length), "N", out session) ||
            !String.Equals(Self, Path.Combine(TempRoot(), name, Installation.Uninstaller),
                           StringComparison.OrdinalIgnoreCase))
            throw new IOException("卸载工作副本位置无效。");
        Installation.CheckParents(new DirectoryInfo(folder));
        string original;
        using (var parent = Process.GetProcessById(parentId))
        using (var ready = EventWaitHandle.OpenExisting(EventPrefix + session.ToString("N"))) {
            // GetProcessById is lazy. Keep the original process handle through
            // ExitCode; WaitForExit alone can close its temporary wait handle.
            if (parent.Handle == IntPtr.Zero) throw new IOException("无法确认原卸载程序。");
            original = parent.MainModule.FileName;
            Verified(original);
            testFolder = folder;
            ready.Set();
            if (!parent.WaitForExit(30000) || parent.ExitCode != 0)
                throw new IOException("原卸载程序尚未正常退出。");
        }
        stage = "remove";
        using (Installation.Exclusive()) {
            var state = Verified(original);
            using (var changes = new Changes(state)) {
                changes.Link(false, null);
                if (state.Desktop) changes.Link(true, null);
                foreach (string item in state.Hashes.Keys) {
                    Installation.CheckFile(state.Location, item, state);
                    changes.Replace(Path.Combine(state.Location, item), null);
                }
                changes.Register(null);
                changes.Committed = true;
            }
            try { Directory.Delete(state.Location, false); }
            catch (IOException) { /* Keep all remaining user files. */ }
        }
    }

    [STAThread]
    static int Main(string[] args)
    {
        bool worker = args.Length == 2 && (args[0] == "--worker" || args[0] == "--worker-quiet");
        bool quiet = worker ? args[0] == "--worker-quiet" : args.Length == 1 && args[0] == "--quiet";
        int parentId = 0;
        if (worker ? !int.TryParse(args[1], out parentId) || parentId <= 0 : !quiet && args.Length != 0)
            return 87;
        Application.EnableVisualStyles();
        if (!worker && !quiet && MessageBox.Show("确定卸载行鉴？\n对账文件、保存的规则和偏好设置都会保留。",
            Installation.Title, MessageBoxButtons.OKCancel, MessageBoxIcon.None,
            MessageBoxDefaultButton.Button2) != DialogResult.OK) return 1602;
        int result = 1603, detail = 0;
        string stage = "handoff";
        string testFolder = null;
        try {
            if (worker) {
                Remove(parentId, ref testFolder, ref stage);
                stage = "complete";
                if (!quiet) MessageBox.Show("行鉴已卸载。", Installation.Title);
            } else HandOff(quiet);
            result = 0;
        } catch (Exception error) {
            detail = error.HResult;
            Console.Error.WriteLine("RowLens uninstall error " + error.HResult.ToString("X8"));
            if (!quiet) MessageBox.Show(error is IOException ? error.Message :
                "卸载未完成。请关闭行鉴，检查当前用户的文件夹权限后重试。", Installation.Title);
        }
        // Only the isolated verification account opts in. The parent exiting
        // indicates dispatch, not successful removal of the installed files.
        if (quiet && testFolder != null && IsTest()) {
            string file = Path.Combine(testFolder, "status.tmp");
            using (var output = new StreamWriter(new FileStream(file, FileMode.CreateNew, FileAccess.Write)))
                output.Write(result + " " + stage + " " + detail.ToString("X8"));
            File.Move(file, Path.Combine(testFolder, "status"));
        }
        return result;
    }
}
