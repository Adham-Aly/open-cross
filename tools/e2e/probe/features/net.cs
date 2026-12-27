// .NET Framework program: prints its runtime and, with -DWINDOW, shows a form for a moment.
using System;
#if WINDOW
using System.Drawing;
using System.Windows.Forms;
#endif
static class Net {
    [STAThread]
    static int Main() {
        Console.WriteLine("runtime {0}, {1}-bit, {2}, culture {3}", Environment.Version, IntPtr.Size * 8, Environment.OSVersion, System.Globalization.CultureInfo.CurrentCulture.Name);
        var mono = Type.GetType("Mono.Runtime");
        Console.WriteLine(mono == null ? "not Mono" : "Mono");
#if WINDOW
        var f = new Form { Text = "OC net form", ClientSize = new Size(320, 160), StartPosition = FormStartPosition.Manual, Location = new Point(80, 80) };
        f.Controls.Add(new Label { Text = "Hello from Windows Forms", AutoSize = true, Location = new Point(20, 20) });
        f.Controls.Add(new Button { Text = "Button", Location = new Point(20, 60) });
        var t = new Timer { Interval = 1500 };
        t.Tick += delegate {
            t.Stop();
            var picture = new Bitmap(f.Width, f.Height);
            f.DrawToBitmap(picture, new Rectangle(0, 0, f.Width, f.Height));
            picture.Save("form.png");
            Console.WriteLine("form shown {0}x{1}", f.ClientSize.Width, f.ClientSize.Height);
            f.Close();
        };
        f.Shown += delegate { t.Start(); };
        Application.Run(f);
#endif
        return 5;
    }
}
