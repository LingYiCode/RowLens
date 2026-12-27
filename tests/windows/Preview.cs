// Render only the wizard client area, with a synthetic path. No screen
// capture, installation, account settings, registry access or UI automation.
using System;
using System.Drawing;
using System.Drawing.Imaging;
using System.IO;
using System.Reflection;
using System.Runtime.Serialization;
using System.Windows.Forms;

static class Preview
{
    const BindingFlags Private = BindingFlags.Instance | BindingFlags.NonPublic;

    [STAThread]
    static void Main(string[] args)
    {
        Application.EnableVisualStyles();
        Application.SetCompatibleTextRenderingDefault(false);
        Assembly setup = Assembly.LoadFrom(args[0]);
        var wizard = setup.GetType("Wizard", true);
        var empty = FormatterServices.GetUninitializedObject(setup.GetType("Install", true));
        Directory.CreateDirectory(args[1]);
        foreach (float scale in new[] { 1f, 1.25f, 1.5f }) {
            using (var form = (Form)Activator.CreateInstance(wizard, Private, null, new object[] { empty, scale }, null)) {
                form.StartPosition = FormStartPosition.Manual;
                form.Location = new Point(-32000, -32000);
                form.FormBorderStyle = FormBorderStyle.None;
                form.ShowInTaskbar = false;
                form.Opacity = 0;
                form.Show();
                var box = (TextBox)wizard.GetField("folder", Private).GetValue(form);
                box.Text = @"D:\我的工具\RowLens";
                var next = (Button)wizard.GetField("next", Private).GetValue(form);
                var back = (Button)wizard.GetField("back", Private).GetValue(form);
                if (form.AcceptButton != next || next.Text != "下一步" ||
                    form.CancelButton != (Button)wizard.GetField("cancel", Private).GetValue(form))
                    throw new InvalidOperationException("Welcome keyboard navigation is unavailable.");
                next.PerformClick();
                if (!back.Visible || !box.Visible || box.ReadOnly || !box.Focus())
                    throw new InvalidOperationException("The installation folder is not keyboard accessible.");
                back.PerformClick();
                if (form.Contains(box) || back.Visible) throw new InvalidOperationException("Cannot return to the welcome step.");
                wizard.GetField("result", Private).SetValue(form, 0);
                var names = new[] { "welcome", "options", "confirm", null, "finish" };
                for (int i = 0; i < names.Length; i++) {
                    if (names[i] == null) continue;
                    wizard.GetMethod("ShowPage", Private).Invoke(form, new object[] { i });
                    Application.DoEvents();
                    using (var image = new Bitmap(form.Width, form.Height)) {
                        form.DrawToBitmap(image, form.ClientRectangle);
                        var file = names[i] + "-" + (int)(100 * scale) + ".png";
                        image.Save(Path.Combine(args[1], file), ImageFormat.Png);
                    }
                }
            }
        }
    }
}
