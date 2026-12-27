// Apache-2.0. The registered entry point accepts no paths or commands.
using System;
using System.IO;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Windows.Forms;

internal static class Uninstall
{
    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    struct Operation
    {
        public IntPtr Window;
        public uint Action;
        public string Source;
        public string Destination;
        public ushort Flags;
        public bool Cancelled;
        public IntPtr Mappings;
        public string Progress;
    }

    [DllImport("shell32.dll", CharSet = CharSet.Unicode)]
    static extern int SHFileOperation(ref Operation request);

    static void RecycleSelf(string path)
    {
        // Only move the registered, still-running uninstaller. No wildcard,
        // recursive deletion, shell command, helper process or startup task.
        const ushort Silent = 4, NoConfirm = 16, AllowUndo = 64, NoErrorUI = 1024, NoRecursion = 4096;
        var request = new Operation {
            Action = 3, Source = path + "\0", Flags = Silent | NoConfirm | AllowUndo | NoErrorUI | NoRecursion
        };
        int status = SHFileOperation(ref request);
        if (File.Exists(path)) {
            Console.Error.WriteLine("RowLens recycle error " + status.ToString("X8"));
            throw new IOException("无法移走卸载程序。请检查回收站和文件占用后重试。");
        }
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
                RecycleSelf(self);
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
