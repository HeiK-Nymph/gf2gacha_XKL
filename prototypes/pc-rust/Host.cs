using System;
using System.IO;
using System.Text;
using System.Diagnostics;
using System.Windows.Forms;
using System.Runtime.InteropServices;
using Microsoft.Web.WebView2.Core;
using Microsoft.Web.WebView2.WinForms;
[assembly: System.Reflection.AssemblyVersion("2.0.0.0")]
[assembly: System.Reflection.AssemblyInformationalVersion("2.0.0-beta.1")]

class Host : Form {
    [DllImport("gf2_probe.dll")] static extern IntPtr query(byte[] request, byte[] folder, out int length);
    byte[] folder;
    readonly System.Threading.SemaphoreSlim workers = new System.Threading.SemaphoreSlim(2);
    string records;
    readonly bool bench = Array.IndexOf(Environment.GetCommandLineArgs(), "--bench") >= 0;

    string Query(string msg) {
        int len;
        IntPtr ptr = query(Encoding.UTF8.GetBytes(msg + "\0"),folder,out len);
        try {
            byte[] buf = new byte[len];
            Marshal.Copy(ptr,buf,0,len);
            return Encoding.UTF8.GetString(buf);
        } finally { release(ptr); }
    }

    bool SelectFolder() {
        var args = Environment.GetCommandLineArgs();
        int index = Array.IndexOf(args, "--records");
        if (index >= 0 && index + 1 < args.Length && Directory.Exists(args[index+1])) {
            records = Path.GetFullPath(args[index+1]);
        } else {
            if (smoke || index >= 0) return false;
            var docs = Environment.GetFolderPath(Environment.SpecialFolder.MyDocuments);
            var expected = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.UserProfile),"Documents");
            if (!docs.StartsWith(@"C:\", StringComparison.OrdinalIgnoreCase) ||
                !String.Equals(docs,expected,StringComparison.OrdinalIgnoreCase) ||
                (File.GetAttributes(docs) & FileAttributes.ReparsePoint) != 0) {
                using (var picker = new FolderBrowserDialog { Description = "文档位置已重定向。请选择本地记录目录，导入时会向这里写入新账号。" }) {
                    if (picker.ShowDialog() != DialogResult.OK) return false;
                    records = picker.SelectedPath;
                }
            } else {
                var data = Path.Combine(docs,"gf2gacha_XKL");
                Directory.CreateDirectory(data);
                if ((File.GetAttributes(data) & FileAttributes.ReparsePoint) != 0) return false;
                records = Directory.CreateDirectory(Path.Combine(data,"records")).FullName;
            }
        }
        if ((File.GetAttributes(records) & FileAttributes.ReparsePoint) != 0) throw new IOException("记录目录不能为链接");
        folder = Encoding.UTF8.GetBytes(records + "\0");
        return true;
    }
    [DllImport("gf2_probe.dll")] static extern void release(IntPtr ptr);
    readonly string root = AppDomain.CurrentDomain.BaseDirectory;
    const string page = "https://probe.invalid/index.html";
    readonly WebView2 view = new WebView2 { Dock = DockStyle.Fill };
    readonly bool smoke = Array.IndexOf(Environment.GetCommandLineArgs(), "--smoke") >= 0;
    readonly Timer timeout = new Timer { Interval = 20000 };
    bool finished;

    void Report(string message) {
        if (finished) return;
        finished = true;
        timeout.Stop();
        Text = "夏克里助手 2.0.0 测试版 | " + (message.StartsWith("PASS ") ? records : message);
        if (!smoke) return;
        var ms = (DateTime.Now - Process.GetCurrentProcess().StartTime).TotalMilliseconds;
        Console.WriteLine("{0} {1:F0} ms", message, ms);
        Environment.ExitCode = message.StartsWith("PASS ") ? 0 : 1;
        BeginInvoke(new Action(Close));
    }

    bool busy;
    async System.Threading.Tasks.Task Local(string action) {
        if (busy || smoke) return;
        busy = true;
        try {
            if (action == "local_folder") {
                Process.Start("explorer.exe", "\"" + records + "\"");
            } else if (action == "local_migrate") {
                using (var picker = new FolderBrowserDialog { Description="选择旧版安装目录或抽卡记录目录。仅复制记录，保留原文件。",ShowNewFolderButton=false }) {
                    if (picker.ShowDialog(this)!=DialogResult.OK) return;
                    string source=picker.SelectedPath;
                    Text="正在校验并导入记录…";
                    string result=await System.Threading.Tasks.Task.Run(()=>Records.Import(source,records));
                    MessageBox.Show(this,result,"导入结果");
                    view.Reload();
                }
            } else if (action == "local_backup") {
                using (var picker = new SaveFileDialog { Filter="抽卡记录备份|*.zip",FileName="gf2-records-"+DateTime.Now.ToString("yyyyMMdd-HHmmss")+".zip" }) {
                    if (picker.ShowDialog(this)!=DialogResult.OK) return;
                    string output=picker.FileName;
                    if (File.Exists(output)) throw new IOException("文件已存在，请选择新的文件名。");
                    int n=await System.Threading.Tasks.Task.Run(()=>Records.Backup(records,output));
                    MessageBox.Show(this,"已备份 "+n+" 个账号。解压后可通过导入旧版记录恢复。","备份完成");
                }
            }
        } catch(Exception error) { MessageBox.Show(this,error.Message,"操作失败"); }
        finally { busy=false; Text="夏克里助手 2.0.0 测试版 | "+records; }
    }

    protected override async void OnShown(EventArgs args) {
        base.OnShown(args);
        FormClosing += (s,e) => { if (busy && e.CloseReason==CloseReason.UserClosing) e.Cancel=true; };
        timeout.Tick += delegate { Report("FAIL timeout"); };
        timeout.Start();
        try {
            string profile = smoke ? Path.Combine(Path.GetTempPath(), "gf2-rust-probe",Guid.NewGuid().ToString())
                : Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData),"gf2gacha_XKL","WebView2-beta");
            var env = await CoreWebView2Environment.CreateAsync(null, profile);
            await view.EnsureCoreWebView2Async(env);
            var web = view.CoreWebView2;
            web.SetVirtualHostNameToFolderMapping("probe.invalid", Path.Combine(root,"ui"), CoreWebView2HostResourceAccessKind.Deny);
            web.NavigationStarting += (s,e) => { e.Cancel = e.Uri != page; };
            web.NewWindowRequested += (s,e) => { e.Handled = true; };
            web.AddWebResourceRequestedFilter("*", CoreWebView2WebResourceContext.All);
            web.WebResourceRequested += (s,e) => {
                if (!e.Request.Uri.StartsWith("https://probe.invalid/", StringComparison.Ordinal))
                    e.Response = env.CreateWebResourceResponse(null, 403, "Offline", "");
            };
            web.WebMessageReceived += async (s,e) => {
                if (e.Source != page) return;
                try {
                    string msg = e.TryGetWebMessageAsString();
                    if (msg.StartsWith("local_")) { await Local(msg); return; }
                    if (msg.StartsWith("PASS ") || msg.StartsWith("FAIL ")) { Report(msg); return; }
                    if (msg == "window_close") { BeginInvoke(new Action(Close)); return; }
                    if (msg == "window_minimize") { WindowState = FormWindowState.Minimized; return; }
                    if (msg == "window_toggle_maximize") {
                        WindowState = WindowState == FormWindowState.Maximized ? FormWindowState.Normal : FormWindowState.Maximized;
                        return;
                    }
                    await workers.WaitAsync();
                    string result;
                    try {
                        if (IsDisposed || view.IsDisposed) return;
                        result = await System.Threading.Tasks.Task.Run(() => Query(msg));
                    } finally { workers.Release(); }
                    if (!IsDisposed && !view.IsDisposed) web.PostWebMessageAsJson(result);
                } catch (Exception error) { Report("FAIL " + error.Message); }
            };
            await web.AddScriptToExecuteOnDocumentCreatedAsync(
                (smoke ? "window.probeSmoke=true;\n" : "") + (bench ? "window.probeBench=true;\n" : "") + File.ReadAllText(Path.Combine(root,"bridge.js")));
            web.Navigate(page);
        } catch (Exception error) { Report("FAIL " + error); }
    }

    [STAThread] static void Main() {
        Application.EnableVisualStyles();
        var app = new Host { Width = 1250, Height = 800, Text = "夏克里助手 2.0.0 测试版" };
        if (app.smoke) Environment.ExitCode = 1;
        try {
            if (!app.SelectFolder()) { Environment.ExitCode = 2; return; }
            if (!app.smoke) {
                var report=Records.Recover(app.records);
                if (report.Length>0) MessageBox.Show(report,"恢复导入");
            }
        } catch (Exception error) {
            if (!app.smoke) MessageBox.Show(error.Message);
            Environment.ExitCode = 2;
            return;
        }
        app.Controls.Add(app.view);
        Application.Run(app);
    }
}
