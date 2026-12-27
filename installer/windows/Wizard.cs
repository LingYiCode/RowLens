// Apache-2.0. WinForms keeps keyboard navigation, focus and screen-reader
// semantics native. All layout measurements use 96-DPI logical pixels.
using System;
using System.Diagnostics;
using System.Drawing;
using System.Drawing.Drawing2D;
using System.IO;
using System.Threading;
using System.Threading.Tasks;
using System.Windows.Forms;

internal sealed class Wizard : Form
{
    static readonly bool Contrast = SystemInformation.HighContrast;
    static readonly Color Ink = Contrast ? SystemColors.WindowText : Color.FromArgb(25, 44, 39);
    static readonly Color Muted = Contrast ? Ink : Color.FromArgb(74, 96, 88);
    static readonly Color Jade = Contrast ? Ink : Color.FromArgb(16, 108, 91);
    static readonly Color Paper = Contrast ? SystemColors.Window : Color.White;
    static readonly Color Soft = Contrast ? Paper : Color.FromArgb(240, 248, 245);
    static readonly Color Line = Contrast ? Ink : Color.FromArgb(221, 231, 227);
    readonly Install install;
    readonly float scale;
    readonly Panel page = new Panel();
    readonly Label counter;
    readonly Label notice;
    readonly Button back, next, cancel;
    readonly TextBox folder;
    readonly CheckBox desktop, open;
    CancellationTokenSource stopping;
    int step;
    int result = 1602;

    int Px(int value) { return (int)Math.Round(value * scale); }

    T Place<T>(Control parent, T control, int x, int y, int w, int h) where T : Control
    {
        control.SetBounds(Px(x), Px(y), Px(w), Px(h));
        control.TabIndex = parent.Controls.Count;
        parent.Controls.Add(control);
        return control;
    }

    Label TextAt(Control parent, string value, int x, int y, int w, int h, int size, Color color, bool bold)
    {
        return Place(parent, new Label {
            Text = value, ForeColor = color, BackColor = Color.Transparent,
            Font = new Font("Microsoft YaHei UI", Px(size), bold ? FontStyle.Bold : FontStyle.Regular, GraphicsUnit.Pixel),
            UseMnemonic = false, AutoEllipsis = true, TextAlign = ContentAlignment.MiddleLeft
        }, x, y, w, h);
    }

    void Round(Control control)
    {
        // Keep native controls, keyboard focus and high contrast. Only paint
        // over their outside corners, including when rendered to a bitmap.
        if (Contrast) return;
        control.Paint += (s, e) => {
            using (var path = new GraphicsPath(FillMode.Alternate))
            using (var brush = new SolidBrush(control.Parent.BackColor)) {
                int d = Px(16), r = control.Width - d, b = control.Height - d;
                path.AddRectangle(Rectangle.Inflate(control.ClientRectangle, 2, 2));
                path.AddArc(0, 0, d, d, 180, 90);
                path.AddArc(r, 0, d, d, 270, 90);
                path.AddArc(r, b, d, d, 0, 90);
                path.AddArc(0, b, d, d, 90, 90);
                path.CloseFigure();
                e.Graphics.SmoothingMode = SmoothingMode.AntiAlias;
                e.Graphics.FillPath(brush, path);
            }
        };
    }

    Button ActionButton(Control parent, string text, int x, int y, int w, bool primary, EventHandler click)
    {
        var button = Place(parent, new Button {
            Text = text, FlatStyle = Contrast ? FlatStyle.System : FlatStyle.Flat,
            ForeColor = primary ? Paper : Ink, BackColor = primary ? Jade : Paper,
            UseVisualStyleBackColor = false
        }, x, y, w, 38);
        button.FlatAppearance.BorderSize = 0;
        Round(button);
        if (!Contrast) {
            button.FlatAppearance.MouseOverBackColor = primary ? Color.FromArgb(10, 90, 75) : Soft;
        }
        button.Click += click;
        return button;
    }

    internal Wizard(Install state, float previewScale)
    {
        install = state;
        Text = "行鉴 RowLens 安装向导";
        AutoScaleMode = AutoScaleMode.None;
        StartPosition = FormStartPosition.CenterScreen;
        FormBorderStyle = FormBorderStyle.FixedDialog;
        MaximizeBox = false;
        MinimizeBox = false;
        BackColor = Paper;
        ForeColor = Ink;
        using (var graphics = CreateGraphics()) scale = previewScale > 0 ? previewScale : graphics.DpiX / 96;
        ClientSize = new Size(Px(604), Px(410));
        Font = new Font("Microsoft YaHei UI", Px(14), FontStyle.Regular, GraphicsUnit.Pixel);
        Icon = Icon.ExtractAssociatedIcon(Application.ExecutablePath);
        using (var image = new Icon(Icon, Px(36), Px(36))) {
            Place(this, new PictureBox { Image = image.ToBitmap(), SizeMode = PictureBoxSizeMode.Zoom,
                AccessibleName = "行鉴" }, 30, 19, 36, 36);
        }
        TextAt(this, Install.Title, 74, 19, 147, 36, 18, Ink, true);
        TextAt(this, "v" + Package.Version, 222, 21, 100, 34, 13, Muted, false);
        counter = TextAt(this, "", 345, 19, 227, 36, 13, Jade, false);
        counter.TextAlign = ContentAlignment.MiddleRight;
        Place(this, page, 32, 94, 540, 217);
        notice = TextAt(this, "", 32, 302, 540, 35, 12, Contrast ? Ink : Color.FromArgb(154, 62, 24), false);
        notice.AccessibleRole = AccessibleRole.Alert;
        cancel = ActionButton(this, "取消", 24, 356, 80, false, (s, e) => Close());
        back = ActionButton(this, "上一步", 359, 356, 95, false, (s, e) => ShowPage(step - 1));
        next = ActionButton(this, "下一步", 464, 356, 108, true, Next);
        AcceptButton = next;
        CancelButton = cancel;
        folder = new TextBox { Text = install.PreviousPath ?? Install.DefaultPath,
            BorderStyle = BorderStyle.None, BackColor = Paper, ForeColor = Ink,
            AccessibleName = "安装位置", ReadOnly = install.PreviousPath != null };
        desktop = new CheckBox { Text = "在桌面创建快捷方式", Checked = install.HadDesktop };
        open = new CheckBox { Text = "打开行鉴", Checked = true };
        Shown += (s, e) => next.Focus();
        FormClosing += OnClosing;
        ShowPage(0);
    }

    protected override void OnPaint(PaintEventArgs e)
    {
        base.OnPaint(e);
        using (var line = new SolidBrush(Line))
        using (var done = new SolidBrush(Jade)) {
            for (int i = 0; i < 5; i++)
                e.Graphics.FillRectangle(i <= step ? done : line, Px(32 + 109 * i), Px(73), Px(104), Px(3));
            e.Graphics.FillRectangle(line, 0, Px(339), ClientSize.Width, Px(1));
        }
    }

    void Heading(string title, string subtitle)
    {
        TextAt(page, title, 0, 0, 540, 39, 24, Ink, true);
        TextAt(page, subtitle, 0, 42, 540, 31, 14, Muted, false);
    }

    void Details(string first, string a, string second, string b)
    {
        var area = Place(page, new Panel { BackColor = Soft }, 0, 88, 540, 113);
        Round(area);
        TextAt(area, first, 18, 13, 100, 33, 14, Jade, true);
        TextAt(area, a, 125, 13, 396, 33, 13, Ink, false);
        TextAt(area, second, 18, 65, 100, 33, 14, Jade, true);
        TextAt(area, b, 125, 65, 396, 33, 13, Ink, false);
    }

    void LocationField()
    {
        var box = Place(page, new Panel { BackColor = Paper }, 0, 81, folder.ReadOnly ? 540 : 447, 38);
        Place(box, folder, 10, 9, folder.ReadOnly ? 520 : 427, 22);
        box.MouseDown += (s, e) => folder.Focus();
        box.Enter += (s, e) => box.Invalidate();
        box.Leave += (s, e) => box.Invalidate();
        box.Paint += (s, e) => {
            using (var pen = new Pen(box.ContainsFocus ? Jade : Muted, box.ContainsFocus ? Px(2) : 1)) {
                pen.Alignment = PenAlignment.Inset;
                e.Graphics.DrawRectangle(pen, 0, 0, box.Width - 1, box.Height - 1);
            }
        };
        if (!folder.ReadOnly) {
            var browse = ActionButton(page, "浏览", 455, 81, 85, false, Browse);
            browse.BackColor = Soft;
            browse.ForeColor = Jade;
            if (!Contrast) browse.FlatAppearance.MouseOverBackColor = Line;
        }
    }

    internal void ShowPage(int index)
    {
        step = index;
        var stages = new [] { "欢迎", "安装选项", "确认安装", "正在安装", "完成" };
        counter.Text = stages[index] + "    " + (index + 1) + " / 5";
        notice.Text = "";
        page.SuspendLayout();
        foreach (Control saved in new Control[] { folder, desktop, open })
            if (saved.Parent != null) saved.Parent.Controls.Remove(saved);
        while (page.Controls.Count != 0) page.Controls[0].Dispose();
        back.Visible = index == 1 || index == 2;
        next.Enabled = index != 3;
        next.Text = index == 2 ? "安装" : index == 4 ? "完成" : "下一步";
        cancel.Visible = index < 4;
        cancel.Enabled = true;
        if (index == 0) {
            Heading("欢迎安装行鉴", "在本机核对两份 CSV，逐条审阅新增、删除和修改。");
            Details("当前账户", "无需管理员权限，其他账户的应用保持不变。",
                "本地处理", "对账文件留在本机，无需上传。");
        } else if (index == 1) {
            Heading("选择安装位置", folder.ReadOnly ? "将更新此账户已安装的行鉴，保留现有位置。" :
                "可使用默认位置，或选择自己拥有的本机文件夹。");
            LocationField();
            TextAt(page, "开始菜单将添加“行鉴 RowLens”。", 0, 126, 520, 30, 13, Muted, false);
            Place(page, desktop, 0, 162, 470, 32);
        } else if (index == 2) {
            Heading("准备安装", "确认位置和快捷方式后，点击“安装”。");
            Details("安装位置", folder.Text, "快捷方式", desktop.Checked ? "开始菜单、桌面" : "开始菜单");
        } else if (index == 4) {
            Heading("安装完成", result == 3010 ? "请在重启后从开始菜单打开行鉴。" : "以后可从开始菜单打开行鉴。");
            var help = Place(page, new Panel { BackColor = Soft }, 0, 83, 540, 78);
            Round(help);
            TextAt(help, install.PreviousPath == null ? "首次打开可以跟着示例练习，按 Esc 跳过。" :
                "已保留你在此账户中的偏好设置。", 16, 8, 510, 30, 14, Ink, true);
            TextAt(help, "需要时，打开“帮助”中的“操作引导”即可重看。", 16, 38, 510, 30, 13, Muted, false);
            Place(page, open, 0, 169, 480, 34);
            open.Visible = result == 0;
        }
        page.ResumeLayout();
        if (index != 3) next.Focus();
        Invalidate();
    }

    void Browse(object sender, EventArgs args)
    {
        using (var picker = new FolderBrowserDialog { Description = "选择行鉴专用的本机文件夹", SelectedPath = folder.Text }) {
            if (picker.ShowDialog(this) == DialogResult.OK) folder.Text = picker.SelectedPath;
        }
        folder.Focus();
    }

    void OnClosing(object sender, FormClosingEventArgs args)
    {
        if (stopping == null) return;
        args.Cancel = true;
        cancel.Enabled = false;
        notice.Text = "正在请求取消，请等待 Windows 完成当前操作。";
        stopping.Cancel();
    }

    async void Next(object sender, EventArgs args)
    {
        if (step == 0) { ShowPage(1); return; }
        if (step == 4) {
            if (open.Checked && result == 0) {
                try {
                    Process.Start(new ProcessStartInfo(Path.Combine(folder.Text, Install.DesktopExe)) {
                        WorkingDirectory = folder.Text, UseShellExecute = false
                    });
                } catch (Exception) {
                    open.Checked = false;
                    notice.Text = "应用已安装。请尝试从开始菜单打开行鉴。";
                    return;
                }
            }
            Close();
            return;
        }
        if (step == 3) return;
        try {
            string destination = install.Validate(folder.Text, desktop.Checked);
            bool createDesktop = desktop.Checked;
            folder.Text = destination;
            if (step == 1) { ShowPage(2); return; }
            using (var token = new CancellationTokenSource()) {
                stopping = token;
                ShowPage(3);
                Heading("正在安装行鉴", "Windows 正在准备安装，请稍候。");
                Place(page, new ProgressBar { Style = ProgressBarStyle.Marquee, AccessibleName = "安装进度" }, 0, 105, 540, 10);
                var label = TextAt(page, "", 0, 129, 540, 36, 14, Jade, false);
                result = await Task.Run(() => install.Run(destination, createDesktop, token.Token,
                    message => Invoke(new Action(() => label.Text = message))));
                stopping = null;
            }
            if (result == 0 || result == 3010) ShowPage(4);
            else {
                ShowPage(2);
                notice.Text = Reason(result);
            }
        } catch (Exception error) {
            stopping = null;
            ShowPage(1);
            notice.Text = error is IOException ? error.Message : "请检查目录是否可写，或选择其他位置。";
            folder.Focus();
        }
    }

    static string Reason(int code)
    {
        switch (code) {
            case 1602: return "安装已取消。";
            case 1618: return "Windows 正在安装其他应用，请稍后重试。";
            case 1625: return "设备策略不允许安装，请联系管理员。";
            case 1638: return "此账户已安装较新版本。";
            default: return "安装未完成（" + code + "）。请关闭行鉴，检查磁盘空间和文件夹权限后重试。";
        }
    }

    [STAThread]
    static int Main(string[] args)
    {
        try {
            var install = new Install();
            if (args.Length != 0) {
                if (args[0] != "--quiet") return 87;
                string destination = install.PreviousPath ?? Install.DefaultPath;
                bool shortcut = install.HadDesktop;
                for (int i = 1; i < args.Length; i++) {
                    if (args[i] == "--desktop") shortcut = true;
                    else if (args[i] == "--no-desktop") shortcut = false;
                    else if (args[i] == "--dir" && i + 1 < args.Length) destination = args[++i];
                    else return 87;
                }
                return install.Run(destination, shortcut, CancellationToken.None, message => {});
            }
            Application.EnableVisualStyles();
            Application.SetCompatibleTextRenderingDefault(false);
            using (var form = new Wizard(install, 0)) {
                Application.Run(form);
                return form.result;
            }
        } catch (Exception) {
            if (args.Length == 0)
                MessageBox.Show("无法准备安装。请检查当前用户的本地目录是否可用。", Install.Title,
                    MessageBoxButtons.OK, MessageBoxIcon.Warning);
            return 1603;
        }
    }
}
