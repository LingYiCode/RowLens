// Apache-2.0. The registered entry point accepts no paths or commands.
using Microsoft.Win32.SafeHandles;
using System;
using System.IO;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Windows.Forms;

internal static class Uninstall
{
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern SafeFileHandle CreateFile(string path, uint access, FileShare share, IntPtr security,
                                            FileMode mode, uint flags, IntPtr template);

    [DllImport("kernel32.dll", SetLastError = true)]
    static extern bool SetFileInformationByHandle(SafeFileHandle file, int type, ref uint value, uint size);

    static IOException RemovalError()
    {
        int error = Marshal.GetLastWin32Error();
        Console.Error.WriteLine("RowLens removal error " + error.ToString("X8"));
        return new IOException("无法移除卸载程序，请检查文件占用、权限和文件系统支持后重试。");
    }

    static void RemoveRegisteredSelf(Installation state)
    {
        // Windows 10+ supports unlinking a name on handle close. Existing
        // handles stay valid until closed. Respect DELETE rights, sharing
        // restrictions and the read-only attribute. Never use a caller path.
        const uint Read = 0x80000000, Delete = 0x10000, OpenReparsePoint = 0x200000;
        const int FileDispositionInfoEx = 21;
        const uint DispositionDelete = 1, PosixSemantics = 2;
        var self = Assembly.GetExecutingAssembly().Location;
        using (var handle = CreateFile(self, Read | Delete, FileShare.Read | FileShare.Delete,
                                      IntPtr.Zero, FileMode.Open, OpenReparsePoint, IntPtr.Zero)) {
            if (handle.IsInvalid) throw RemovalError();
            using (var stream = new FileStream(handle, FileAccess.Read)) {
                if (Installation.Hash(stream) != state.Hashes[Installation.Uninstaller])
                    throw new IOException("卸载程序已变化，请检查安装位置。");
                uint mode = DispositionDelete | PosixSemantics;
                if (!SetFileInformationByHandle(handle, FileDispositionInfoEx, ref mode, sizeof(uint)))
                    throw RemovalError();
            }
        }
        if (File.Exists(self)) throw new IOException("卸载程序仍在使用中，请关闭后重试。");
    }

    static void Remove()
    {
        using (Installation.Exclusive()) {
            var state = Installation.Current();
            string self = Assembly.GetExecutingAssembly().Location;
            string folder = Installation.CheckFolder(Path.GetDirectoryName(self));
            if (state == null || !String.Equals(state.Location, folder, StringComparison.OrdinalIgnoreCase) ||
                Path.GetFileName(self) != Installation.Uninstaller || state.Version != Package.Version ||
                state.Inventory != Package.Inventory + ";" + Installation.Uninstaller + "=" + Installation.Hash(self))
                throw new IOException("无法核对安装位置或版本。请从“已安装的应用”打开行鉴卸载程序。");
            foreach (string name in state.Hashes.Keys) Installation.CheckFile(folder, name, state);
            using (var changes = new Changes(state)) {
                changes.Link(false, null);
                if (state.Desktop) changes.Link(true, null);
                foreach (var name in Installation.Parse(Package.Inventory).Keys) {
                    Installation.CheckFile(folder, name, state);
                    changes.Replace(Path.Combine(folder, name), null);
                }
                changes.Register(null);
                RemoveRegisteredSelf(state);
                changes.Committed = true;
            }
            try { Directory.Delete(folder, false); }
            catch (IOException) { /* Keep the directory and all user files. */ }
        }
    }

    [STAThread]
    static int Main(string[] args)
    {
        bool quiet = args.Length == 1 && args[0] == "--quiet";
        if (!quiet && args.Length != 0) return 87;
        Application.EnableVisualStyles();
        if (!quiet && MessageBox.Show("确定卸载行鉴？\n对账文件、保存的规则和偏好设置都会保留。",
            Installation.Title, MessageBoxButtons.OKCancel, MessageBoxIcon.None,
            MessageBoxDefaultButton.Button2) != DialogResult.OK) return 1602;
        try {
            Remove();
            if (!quiet) MessageBox.Show("行鉴已卸载。", Installation.Title);
            return 0;
        } catch (Exception error) {
            Console.Error.WriteLine("RowLens uninstall error " + error.HResult.ToString("X8"));
            if (!quiet) MessageBox.Show(error is IOException ? error.Message :
                "卸载未完成。请关闭行鉴，检查当前用户的文件夹权限后重试。", Installation.Title);
            return 1603;
        }
    }
}
