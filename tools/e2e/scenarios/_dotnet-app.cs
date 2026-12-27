// A small .NET program with the parts that bring their own native libraries: Windows Forms with its drawing, and WPF.
using System;
using System.Drawing;
using System.Windows.Forms;

static class App
{
    [STAThread]
    static int Main(string[] words)
    {
        Console.WriteLine("dotnet: {0}, {1}-bit, {2}", Environment.Version, IntPtr.Size * 8, string.Join("|", words));
        using (var form = new Form { Text = "Fx .NET", ClientSize = new Size(300, 200), BackColor = Color.Lime })
        using (var picture = new Bitmap(300, 200))
        {
            form.Controls.Add(new Button { Text = "Close", Dock = DockStyle.Bottom });
            form.CreateControl();
            form.DrawToBitmap(picture, new Rectangle(0, 0, 300, 200));
            Console.WriteLine("forms: {0}", picture.GetPixel(150, 100).ToArgb().ToString("x"));
        }
        Wpf();
        return 0;
    }

    static void Wpf()
    {
        var text = new System.Windows.Controls.TextBlock { Text = "Fx .NET", FontSize = 20 };
        text.Measure(new System.Windows.Size(1000, 1000));
        Console.WriteLine("wpf: {0}", text.DesiredSize.Width > 10 ? "measured" : "empty");
    }
}
