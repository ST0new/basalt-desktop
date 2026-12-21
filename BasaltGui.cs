// Basalt 简易启动器 —— 只做命令封装：启动/停止服务、上下文与 KV 切换、doctor 预检、打开网页、查看日志。
// 编译：见同目录 build.ps1（使用 .NET Framework 4.8 自带 csc，无需 Visual Studio）。
// 兼容 C# 5 语法（系统自带 csc 版本）。
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Drawing;
using System.IO;
using System.Net;
using System.Net.NetworkInformation;
using System.Management;
using System.Text;
using System.Text.RegularExpressions;
using System.Threading;
using System.Threading.Tasks;
using System.Windows.Forms;

namespace BasaltSimpleGui
{
    internal static class Program
    {
        [STAThread]
        private static int Main(string[] args)
        {
            if (args != null && args.Length >= 1 &&
                string.Equals(args[0], "--print-command", StringComparison.OrdinalIgnoreCase))
            {
                // 交互终端里运行时附着到父控制台；输出被重定向（管道/文件）时直接写继承的句柄
                if (!Console.IsOutputRedirected) Native.AttachConsole(-1);
                try { Console.OutputEncoding = Encoding.UTF8; } catch { }
                AppConfig cfg = AppConfig.Load();
                Console.WriteLine(LaunchPlan.BuildDisplayCommand(cfg));
                Console.WriteLine("LogFile: " + LaunchPlan.LogPath);
                return 0;
            }

            if (args != null && args.Length >= 1 &&
                string.Equals(args[0], "--check-env", StringComparison.OrdinalIgnoreCase))
            {
                if (!Console.IsOutputRedirected) Native.AttachConsole(-1);
                try { Console.OutputEncoding = Encoding.UTF8; } catch { }
                AppConfig cfg = AppConfig.Load();
                Console.WriteLine("Command: " + LaunchPlan.BuildDisplayCommand(cfg));
                int port;
                int.TryParse(cfg.Port, out port);
                string detail;
                HealthState hs = HealthProbe.Probe(port, out detail);
                Console.WriteLine("Health: " + hs);
                if (!string.IsNullOrEmpty(detail))
                    Console.WriteLine("HealthBody: " + (detail.Length > 300 ? detail.Substring(0, 300) : detail));
                int ext = BasaltProcessFinder.FindExternalLauncherPid(cfg.Model);
                Console.WriteLine("ExternalBasaltLauncherPid: " + ext);
                if (ext > 0)
                {
                    ProcInfo pi = BasaltProcessFinder.TryGetProcess(ext);
                    if (pi != null) Console.WriteLine("Process: " + pi.Name + " | " + pi.CommandLine);
                }
                return 0;
            }

            Application.EnableVisualStyles();
            Application.SetCompatibleTextRenderingDefault(false);
            Application.Run(new MainForm());
            return 0;
        }
    }

    internal static class Native
    {
        [System.Runtime.InteropServices.DllImport("kernel32.dll")]
        public static extern bool AttachConsole(int processId);
    }

    // ---------- 配置：exe 同目录 basalt-gui.ini（简单 Key=Value） ----------
    internal sealed class AppConfig
    {
        public string Root = @"C:\Basalt";
        public string Model = "";
        public string Context = "32768";
        public string Kv = "int8";
        public string Extra = "--drafter mtp --ple-io direct --vision dynamic --fit-max-tokens";
        public string Port = "8080";

        public static string IniPath
        {
            get { return Path.Combine(AppDomain.CurrentDomain.BaseDirectory, "basalt-gui.ini"); }
        }

        public static AppConfig Load()
        {
            AppConfig c = new AppConfig();
            try
            {
                if (File.Exists(IniPath))
                {
                    string[] lines = File.ReadAllLines(IniPath, Encoding.UTF8);
                    foreach (string raw in lines)
                    {
                        string line = raw.Trim();
                        if (line.Length == 0 || line.StartsWith("#") || line.StartsWith(";") || line.StartsWith("[")) continue;
                        int eq = line.IndexOf('=');
                        if (eq <= 0) continue;
                        string key = line.Substring(0, eq).Trim();
                        string val = line.Substring(eq + 1).Trim();
                        if (key == "Root") c.Root = val;
                        else if (key == "Model") c.Model = val;
                        else if (key == "Context") c.Context = val;
                        else if (key == "Kv") c.Kv = val;
                        else if (key == "Extra") c.Extra = val;
                        else if (key == "Port") c.Port = val;
                    }
                }
            }
            catch { /* 配置坏了就用默认值 */ }

            if (string.IsNullOrEmpty(c.Model))
            {
                string first = PickDefaultModel(c.Root);
                if (first != null) c.Model = first;
            }
            return c;
        }

        public void Save()
        {
            StringBuilder sb = new StringBuilder();
            sb.AppendLine("# Basalt 简易启动器配置（可手动编辑）");
            sb.AppendLine("Root=" + Root);
            sb.AppendLine("Model=" + Model);
            sb.AppendLine("Context=" + Context);
            sb.AppendLine("Kv=" + Kv);
            sb.AppendLine("Extra=" + Extra);
            sb.AppendLine("Port=" + Port);
            File.WriteAllText(IniPath, sb.ToString(), new UTF8Encoding(false));
        }

        public static string PickDefaultModel(string root)
        {
            try
            {
                string dir = Path.Combine(root ?? "", "models");
                if (!Directory.Exists(dir)) return null;
                string[] files = Directory.GetFiles(dir, "*.basalt", SearchOption.TopDirectoryOnly);
                if (files.Length == 0) return null;
                Array.Sort(files, StringComparer.OrdinalIgnoreCase);
                return files[0];
            }
            catch { return null; }
        }
    }

    internal sealed class ModelItem
    {
        public readonly string Path;
        public ModelItem(string path) { Path = path; }
        public override string ToString()
        {
            try { return System.IO.Path.GetFileName(Path); }
            catch { return Path; }
        }
    }

    // ---------- 命令构造：所有路径加引号；启动走 cmd 重定向，预检直接调 exe ----------
    internal static class LaunchPlan
    {
        public static string LogPath
        {
            get { return Path.Combine(AppDomain.CurrentDomain.BaseDirectory, "basalt-gui-server.log"); }
        }

        public static string EngineExe(string root)
        {
            return Path.Combine(root ?? "", "bin", "basalt.exe");
        }

        // 给直接启动的进程用的单参数引号转义（CommandLineToArgvW 规则）
        public static string Q(string value)
        {
            if (value == null) value = "";
            StringBuilder sb = new StringBuilder();
            sb.Append('"');
            int backslashes = 0;
            foreach (char ch in value)
            {
                if (ch == '\\')
                {
                    backslashes++;
                    sb.Append('\\');
                }
                else if (ch == '"')
                {
                    sb.Append('\\', backslashes + 1);
                    sb.Append('"');
                    backslashes = 0;
                }
                else
                {
                    backslashes = 0;
                    sb.Append(ch);
                }
            }
            sb.Append('"');
            return sb.ToString();
        }

        // 界面上展示 / 复制用的完整命令（不含日志重定向）
        public static string BuildDisplayCommand(AppConfig c)
        {
            StringBuilder sb = new StringBuilder();
            sb.Append(Q(EngineExe(c.Root)));
            sb.Append(" serve ");
            sb.Append(Q(c.Model));
            sb.Append(" --port ").Append(c.Port.Trim());
            sb.Append(" --max-context ").Append(c.Context.Trim());
            sb.Append(" --kv ").Append(c.Kv.Trim());
            string extra = (c.Extra ?? "").Trim();
            if (extra.Length > 0) { sb.Append(' '); sb.Append(extra); }
            return sb.ToString();
        }

        // doctor 预检命令参数（doctor 接受与 serve 相同的服务端参数）
        public static string BuildDoctorArguments(AppConfig c)
        {
            StringBuilder sb = new StringBuilder();
            sb.Append("doctor ");
            sb.Append(Q(c.Model));
            sb.Append(" --port ").Append(c.Port.Trim());
            sb.Append(" --max-context ").Append(c.Context.Trim());
            sb.Append(" --kv ").Append(c.Kv.Trim());
            string extra = (c.Extra ?? "").Trim();
            if (extra.Length > 0) { sb.Append(' '); sb.Append(extra); }
            return sb.ToString();
        }

        // cmd.exe /c 参数：用环境变量承载路径，外层引号按 cmd /s 规则包裹，
        // 输出追加重定向到日志文件。与参考控制台验证过的写法一致。
        public static string BuildCmdArguments()
        {
            StringBuilder sb = new StringBuilder();
            sb.Append("/d /s /c \"");
            sb.Append("\"%B_EXE%\" serve \"%B_MODEL%\"");
            sb.Append(" --port %B_PORT%");
            sb.Append(" --max-context %B_CTX%");
            sb.Append(" --kv %B_KV%");
            sb.Append(" %B_EXTRA%");
            sb.Append(" >>\"%B_LOG%\" 2>&1");
            sb.Append("\"");
            return sb.ToString();
        }

        public static void ApplyStartEnvironment(ProcessStartInfo psi, AppConfig c)
        {
            psi.EnvironmentVariables["B_EXE"] = EngineExe(c.Root);
            psi.EnvironmentVariables["B_MODEL"] = c.Model;
            psi.EnvironmentVariables["B_PORT"] = c.Port.Trim();
            psi.EnvironmentVariables["B_CTX"] = c.Context.Trim();
            psi.EnvironmentVariables["B_KV"] = c.Kv.Trim();
            psi.EnvironmentVariables["B_EXTRA"] = (c.Extra ?? "").Trim();
            psi.EnvironmentVariables["B_LOG"] = LogPath;
        }
    }

    // ---------- 健康探测：只认 Basalt 自己的 /health，避免把同端口的 node 代理误判为服务 ----------
    internal enum HealthState
    {
        NoResponse,      // 端口无 HTTP 响应
        OtherService,    // 端口有 HTTP 服务但不是 Basalt
        BasaltLoading,   // Basalt 在，但模型还在加载
        BasaltReady      // Basalt 已就绪
    }

    internal static class HealthProbe
    {
        public static HealthState Probe(int port, out string detail)
        {
            detail = "";
            if (port <= 0) return HealthState.NoResponse;
            try
            {
                HttpWebRequest req = (HttpWebRequest)WebRequest.Create("http://127.0.0.1:" + port + "/health");
                req.Method = "GET";
                req.Timeout = 1500;
                req.ReadWriteTimeout = 1500;
                req.Proxy = null;
                using (HttpWebResponse resp = (HttpWebResponse)req.GetResponse())
                using (Stream st = resp.GetResponseStream())
                using (StreamReader sr = new StreamReader(st, Encoding.UTF8))
                {
                    string body = sr.ReadToEnd();
                    detail = body;
                    string compact = body.Replace(" ", "").Replace("\r", "").Replace("\n", "");
                    if (compact.IndexOf("\"service\":\"basalt\"", StringComparison.OrdinalIgnoreCase) >= 0)
                    {
                        if (compact.IndexOf("\"loaded\":true", StringComparison.OrdinalIgnoreCase) >= 0)
                            return HealthState.BasaltReady;
                        return HealthState.BasaltLoading;
                    }
                    return HealthState.OtherService;
                }
            }
            catch (WebException we)
            {
                HttpWebResponse hr = we.Response as HttpWebResponse;
                if (hr != null)
                {
                    try
                    {
                        using (Stream st = hr.GetResponseStream())
                        using (StreamReader sr = new StreamReader(st, Encoding.UTF8))
                        {
                            detail = sr.ReadToEnd();
                            string compact = (detail ?? "").Replace(" ", "");
                            if (compact.IndexOf("\"service\":\"basalt\"", StringComparison.OrdinalIgnoreCase) >= 0)
                                return HealthState.BasaltLoading;
                        }
                    }
                    catch { }
                    return HealthState.OtherService;
                }
                return HealthState.NoResponse;
            }
            catch
            {
                return HealthState.NoResponse;
            }
        }
    }

    // ---------- 外部 Basalt 进程识别（WMI 读命令行），停止时只杀 Basalt 进程树 ----------
    internal sealed class ProcInfo
    {
        public int Pid;
        public int ParentPid;
        public string Name = "";
        public string CommandLine = "";
    }

    internal static class BasaltProcessFinder
    {
        // 找到“basalt.exe serve <模型>”启动器 PID；找不到再退回 python -m serve.server。
        public static int FindExternalLauncherPid(string modelPath)
        {
            string modelName = "";
            try { modelName = Path.GetFileName(modelPath ?? ""); } catch { }

            List<ProcInfo> all = Query();

            // 首选：basalt.exe 的 serve 子命令进程（注意引擎子进程是 “basalt.exe --serve”，不会被 \sserve\s 误匹配）
            foreach (ProcInfo p in all)
            {
                if (!string.Equals(p.Name, "basalt.exe", StringComparison.OrdinalIgnoreCase)) continue;
                if (!Regex.IsMatch(p.CommandLine ?? "", @"\sserve\s")) continue;
                if (modelName.Length > 0 &&
                    (p.CommandLine ?? "").IndexOf(modelName, StringComparison.OrdinalIgnoreCase) < 0) continue;
                return p.Pid;
            }

            // 退回：Python 服务进程
            foreach (ProcInfo p in all)
            {
                if (!string.Equals(p.Name, "python.exe", StringComparison.OrdinalIgnoreCase)) continue;
                if ((p.CommandLine ?? "").IndexOf("serve.server", StringComparison.OrdinalIgnoreCase) < 0) continue;
                if (modelName.Length > 0 &&
                    (p.CommandLine ?? "").IndexOf(modelName, StringComparison.OrdinalIgnoreCase) < 0) continue;
                return p.Pid;
            }
            return 0;
        }

        public static ProcInfo TryGetProcess(int pid)
        {
            foreach (ProcInfo p in Query()) if (p.Pid == pid) return p;
            return null;
        }

        public static List<ProcInfo> Query()
        {
            List<ProcInfo> list = new List<ProcInfo>();
            try
            {
                using (ManagementObjectSearcher searcher = new ManagementObjectSearcher(
                    "SELECT ProcessId, ParentProcessId, Name, CommandLine FROM Win32_Process " +
                    "WHERE Name='basalt.exe' OR Name='python.exe'"))
                using (ManagementObjectCollection results = searcher.Get())
                {
                    foreach (ManagementObject mo in results)
                    {
                        ProcInfo p = new ProcInfo();
                        p.Pid = Convert.ToInt32(mo["ProcessId"]);
                        p.ParentPid = Convert.ToInt32(mo["ParentProcessId"]);
                        p.Name = Convert.ToString(mo["Name"]) ?? "";
                        p.CommandLine = Convert.ToString(mo["CommandLine"]) ?? "";
                        list.Add(p);
                    }
                }
            }
            catch { }
            return list;
        }
    }

    internal sealed class MainForm : Form
    {
        private readonly TextBox txtRoot = new TextBox();
        private readonly ComboBox cmbModel = new ComboBox();
        private readonly ComboBox cmbContext = new ComboBox();
        private readonly ComboBox cmbKv = new ComboBox();
        private readonly TextBox txtPort = new TextBox();
        private readonly TextBox txtExtra = new TextBox();
        private readonly TextBox txtOutput = new TextBox();
        private readonly Label lblStatus = new Label();
        private readonly Button btnStart = new Button();
        private readonly Button btnStop = new Button();
        private readonly Button btnDoctor = new Button();
        private readonly Button btnWeb = new Button();
        private readonly Button btnLog = new Button();
        private readonly Button btnEngineLog = new Button();
        private readonly Button btnCopy = new Button();
        private readonly System.Windows.Forms.Timer timer = new System.Windows.Forms.Timer();

        private Process serverProcess;
        private bool exitNotified;
        private bool busy;

        private static readonly string[] ContextChoices =
            new string[] { "8192", "16384", "32768", "65536", "131072", "262144", "524288", "1048576" };
        private static readonly string[] KvChoices =
            new string[] { "int8", "fp16", "nvfp4", "k8v4", "k8v5", "fp8" };

        public MainForm()
        {
            AppConfig cfg = AppConfig.Load();
            BuildUi();
            LoadConfigToUi(cfg);
            RefreshModelList(cfg.Model);

            timer.Interval = 2000;
            timer.Tick += delegate { RefreshStatus(); };
            timer.Start();

            Load += delegate
            {
                Log("即将执行的命令：");
                Log(LaunchPlan.BuildDisplayCommand(CollectConfig()));
                Log("");
                RefreshStatus();
            };
            FormClosing += delegate { SaveUiToConfig(); };
        }

        // ---------------- UI 布局 ----------------
        private void BuildUi()
        {
            Text = "Basalt 简易启动器";
            StartPosition = FormStartPosition.CenterScreen;
            ClientSize = new Size(736, 600);
            MinimumSize = new Size(700, 560);
            Font = new Font("Microsoft YaHei UI", 9F);

            Label l1 = MkLabel("Basalt 目录：", 12, 17, 92, 23);
            txtRoot.SetBounds(108, 14, 420, 25);
            Button btnBrowse = MkButton("选择目录…", 536, 13, 188, 27);
            btnBrowse.Click += delegate { BrowseRoot(); };

            Label l2 = MkLabel("模型文件：", 12, 50, 92, 23);
            cmbModel.SetBounds(108, 47, 420, 25);
            cmbModel.DropDownStyle = ComboBoxStyle.DropDownList;
            Button btnRefresh = MkButton("刷新模型列表", 536, 46, 188, 27);
            btnRefresh.Click += delegate { RefreshModelList(null); };

            Label l3 = MkLabel("上下文：", 12, 83, 92, 23);
            cmbContext.SetBounds(108, 80, 104, 25);
            cmbContext.DropDownStyle = ComboBoxStyle.DropDown;
            Label l4 = MkLabel("KV 精度：", 222, 83, 66, 23);
            cmbKv.SetBounds(290, 80, 108, 25);
            cmbKv.DropDownStyle = ComboBoxStyle.DropDownList;
            Label l5 = MkLabel("端口：", 408, 83, 44, 23);
            txtPort.SetBounds(454, 80, 70, 25);

            Label l6 = MkLabel("附加参数：", 12, 116, 92, 23);
            txtExtra.SetBounds(108, 113, 616, 25);

            StylePrimary(btnStart, "▶ 启动服务", 12, 148, 120, 32);
            btnStart.Click += delegate { StartService(); };
            StyleNormal(btnStop, "■ 停止服务", 140, 148, 104, 32);
            btnStop.Click += delegate { StopService(); };
            StyleNormal(btnDoctor, "环境 / GPU 检查 (doctor)", 252, 148, 176, 32);
            btnDoctor.Click += delegate { RunDoctor(); };
            StyleNormal(btnWeb, "打开网页界面", 436, 148, 120, 32);
            btnWeb.Click += delegate { OpenWeb(); };

            StyleNormal(btnLog, "查看控制台日志", 12, 188, 140, 28);
            btnLog.Click += delegate { OpenLog(); };
            StyleNormal(btnEngineLog, "打开引擎日志目录", 160, 188, 150, 28);
            btnEngineLog.Click += delegate { OpenEngineLogDir(); };
            StyleNormal(btnCopy, "复制启动命令", 318, 188, 130, 28);
            btnCopy.Click += delegate { CopyCommand(); };

            lblStatus.SetBounds(12, 226, 712, 26);
            lblStatus.BorderStyle = BorderStyle.FixedSingle;
            lblStatus.TextAlign = ContentAlignment.MiddleLeft;
            lblStatus.BackColor = Color.FromArgb(245, 245, 245);
            lblStatus.Padding = new Padding(8, 0, 0, 0);

            txtOutput.SetBounds(12, 258, 712, 300);
            txtOutput.Multiline = true;
            txtOutput.ReadOnly = true;
            txtOutput.ScrollBars = ScrollBars.Vertical;
            txtOutput.WordWrap = true;
            txtOutput.Font = new Font("Consolas", 9F);
            txtOutput.BackColor = Color.FromArgb(30, 30, 30);
            txtOutput.ForeColor = Color.FromArgb(220, 220, 220);
            txtOutput.Anchor = AnchorStyles.Top | AnchorStyles.Bottom | AnchorStyles.Left | AnchorStyles.Right;

            Label lblHint = MkLabel(
                "提示：关闭本窗口不会停止服务；停止请点“停止服务”。引擎详细日志在 %USERPROFILE%\\.cache\\basalt。",
                12, 564, 712, 24);
            lblHint.ForeColor = Color.Gray;
            lblHint.Anchor = AnchorStyles.Bottom | AnchorStyles.Left | AnchorStyles.Right;

            Controls.AddRange(new Control[] {
                l1, txtRoot, btnBrowse,
                l2, cmbModel, btnRefresh,
                l3, cmbContext, l4, cmbKv, l5, txtPort,
                l6, txtExtra,
                btnStart, btnStop, btnDoctor, btnWeb,
                btnLog, btnEngineLog, btnCopy,
                lblStatus, txtOutput, lblHint
            });

            AcceptButton = btnStart;
        }

        private Label MkLabel(string text, int x, int y, int w, int h)
        {
            Label lab = new Label();
            lab.Text = text;
            lab.SetBounds(x, y, w, h);
            lab.TextAlign = ContentAlignment.MiddleLeft;
            return lab;
        }

        private Button MkButton(string text, int x, int y, int w, int h)
        {
            Button b = new Button();
            b.Text = text;
            b.SetBounds(x, y, w, h);
            return b;
        }

        private void StyleNormal(Button b, string text, int x, int y, int w, int h)
        {
            b.Text = text;
            b.SetBounds(x, y, w, h);
            b.FlatStyle = FlatStyle.System;
        }

        private void StylePrimary(Button b, string text, int x, int y, int w, int h)
        {
            b.Text = text;
            b.SetBounds(x, y, w, h);
            b.FlatStyle = FlatStyle.Flat;
            b.FlatAppearance.BorderColor = Color.FromArgb(120, 170, 120);
            b.BackColor = Color.FromArgb(226, 242, 224);
        }

        // ---------------- 配置与模型列表 ----------------
        private void LoadConfigToUi(AppConfig c)
        {
            txtRoot.Text = c.Root;
            cmbContext.Items.Clear();
            foreach (string s in ContextChoices) cmbContext.Items.Add(s);
            if (cmbContext.FindStringExact(c.Context.Trim()) < 0)
                cmbContext.Items.Add(c.Context.Trim());
            cmbContext.Text = c.Context.Trim();

            cmbKv.Items.Clear();
            foreach (string s in KvChoices) cmbKv.Items.Add(s);
            cmbKv.Text = string.IsNullOrEmpty(c.Kv) ? "int8" : c.Kv.Trim();

            txtPort.Text = c.Port.Trim();
            txtExtra.Text = c.Extra;
        }

        private AppConfig CollectConfig()
        {
            AppConfig c = new AppConfig();
            c.Root = txtRoot.Text.Trim();
            ModelItem mi = cmbModel.SelectedItem as ModelItem;
            c.Model = mi != null ? mi.Path : (cmbModel.Text ?? "").Trim();
            c.Context = cmbContext.Text.Trim();
            c.Kv = cmbKv.Text.Trim();
            c.Port = txtPort.Text.Trim();
            c.Extra = txtExtra.Text.Trim();
            return c;
        }

        private void SaveUiToConfig()
        {
            try { CollectConfig().Save(); } catch { }
        }

        private void RefreshModelList(string selectPath)
        {
            string want = selectPath;
            if (string.IsNullOrEmpty(want))
            {
                AppConfig old = CollectConfig();
                want = old.Model;
                if (string.IsNullOrEmpty(want)) want = AppConfig.PickDefaultModel(txtRoot.Text.Trim());
            }

            cmbModel.Items.Clear();
            try
            {
                string dir = Path.Combine(txtRoot.Text.Trim(), "models");
                if (Directory.Exists(dir))
                {
                    string[] files = Directory.GetFiles(dir, "*.basalt", SearchOption.TopDirectoryOnly);
                    Array.Sort(files, StringComparer.OrdinalIgnoreCase);
                    foreach (string f in files) cmbModel.Items.Add(new ModelItem(f));
                }
            }
            catch (Exception ex)
            {
                Log("扫描模型目录失败：" + ex.Message);
            }

            if (!string.IsNullOrEmpty(want))
            {
                foreach (object o in cmbModel.Items)
                {
                    ModelItem mi = (ModelItem)o;
                    if (string.Equals(mi.Path, want, StringComparison.OrdinalIgnoreCase))
                    {
                        cmbModel.SelectedItem = mi;
                        break;
                    }
                }
                if (cmbModel.SelectedIndex < 0 && File.Exists(want))
                {
                    cmbModel.Items.Insert(0, new ModelItem(want));
                    cmbModel.SelectedIndex = 0;
                }
            }
            if (cmbModel.SelectedIndex < 0 && cmbModel.Items.Count > 0) cmbModel.SelectedIndex = 0;
        }

        private void BrowseRoot()
        {
            using (FolderBrowserDialog dlg = new FolderBrowserDialog())
            {
                dlg.Description = "选择 Basalt 安装目录（其中应有 bin\\basalt.exe 和 models 文件夹）";
                if (Directory.Exists(txtRoot.Text.Trim())) dlg.SelectedPath = txtRoot.Text.Trim();
                if (dlg.ShowDialog(this) == DialogResult.OK)
                {
                    txtRoot.Text = dlg.SelectedPath;
                    RefreshModelList(null);
                    SaveUiToConfig();
                }
            }
        }

        // ---------------- 校验 ----------------
        private bool ValidateForRun(AppConfig c, bool needModel)
        {
            if (string.IsNullOrEmpty(c.Root) || !File.Exists(LaunchPlan.EngineExe(c.Root)))
            {
                MessageBox.Show(this, "找不到 basalt.exe：\n" + LaunchPlan.EngineExe(c.Root) +
                    "\n\n请确认 Basalt 目录选择正确（目录下应有 bin\\basalt.exe）。",
                    "路径无效", MessageBoxButtons.OK, MessageBoxIcon.Warning);
                return false;
            }
            if (needModel && (string.IsNullOrEmpty(c.Model) || !File.Exists(c.Model)))
            {
                MessageBox.Show(this, "找不到模型文件，请在“模型文件”下拉框中选择 models 目录下的 .basalt 文件。",
                    "缺少模型", MessageBoxButtons.OK, MessageBoxIcon.Warning);
                return false;
            }
            int port;
            if (!int.TryParse(c.Port, out port) || port < 1 || port > 65535)
            {
                MessageBox.Show(this, "端口必须是 1-65535 的数字，当前为：" + c.Port,
                    "端口无效", MessageBoxButtons.OK, MessageBoxIcon.Warning);
                return false;
            }
            long ctx;
            if (!long.TryParse(c.Context, out ctx) || ctx < 1)
            {
                MessageBox.Show(this, "上下文必须是正整数，当前为：" + c.Context,
                    "上下文无效", MessageBoxButtons.OK, MessageBoxIcon.Warning);
                return false;
            }
            if (string.IsNullOrEmpty(c.Kv))
            {
                MessageBox.Show(this, "请选择 KV 精度（不确定就用 int8，与你之前的命令一致）。",
                    "缺少 KV 精度", MessageBoxButtons.OK, MessageBoxIcon.Warning);
                return false;
            }
            return true;
        }

        // ---------------- 启动 / 停止 ----------------
        private void StartService()
        {
            if (busy) return;
            AppConfig c = CollectConfig();
            if (!ValidateForRun(c, true)) return;

            int port = int.Parse(c.Port);
            string healthDetail;
            HealthState hs = HealthProbe.Probe(port, out healthDetail);
            if (hs == HealthState.BasaltReady || hs == HealthState.BasaltLoading)
            {
                DialogResult r = MessageBox.Show(this,
                    "检测到 Basalt 已在端口 " + port + " 运行" +
                    (hs == HealthState.BasaltLoading ? "（模型加载中）" : "") + "。\n\n点“是”打开网页，点“否”取消本次启动。",
                    "服务已在运行", MessageBoxButtons.YesNo, MessageBoxIcon.Information);
                if (r == DialogResult.Yes) OpenWeb();
                return;
            }
            if (hs == HealthState.OtherService || IsPortListening(port))
            {
                int pidOther = FindLoopbackListenerPid(port);
                string who = DescribePid(pidOther);
                string msg;
                if (hs == HealthState.OtherService)
                {
                    msg = "端口 " + port + " 上的 /health 不是 Basalt 响应" +
                        (who.Length > 0 ? "（监听进程：" + who + "）" : "") + "。\n" +
                        "如果它是转发到 Basalt 的代理，说明 Basalt 可能已在运行，请先取消并在浏览器确认；\n" +
                        "如果是其他程序占用，新服务会因端口冲突启动失败。\n\n仍要尝试启动吗？";
                }
                else
                {
                    msg = "端口 " + port + " 已被监听" +
                        (who.Length > 0 ? "（进程：" + who + "）" : "") +
                        "，但没有 HTTP 响应。\n\n仍要尝试启动吗？";
                }
                DialogResult r = MessageBox.Show(this, msg, "端口被其他程序占用",
                    MessageBoxButtons.YesNo, MessageBoxIcon.Warning);
                if (r != DialogResult.Yes) return;
            }

            SaveUiToConfig();
            try
            {
                ProcessStartInfo psi = new ProcessStartInfo();
                psi.FileName = Path.Combine(Environment.SystemDirectory, "cmd.exe");
                psi.Arguments = LaunchPlan.BuildCmdArguments();
                psi.WorkingDirectory = c.Root;
                psi.UseShellExecute = false;
                psi.CreateNoWindow = true;
                LaunchPlan.ApplyStartEnvironment(psi, c);

                exitNotified = false;
                serverProcess = Process.Start(psi);

                Log("------------------------------------------------------------");
                Log("已启动（PID " + serverProcess.Id + "）：");
                Log(LaunchPlan.BuildDisplayCommand(c));
                Log("控制台日志：" + LaunchPlan.LogPath);
                Log("模型加载需要一些时间，状态变为“服务运行中”后再打开网页。");

                // 2.5 秒后把日志尾部捞到输出框，便于发现立即失败的原因
                ScheduleLogTail(2500);
                ScheduleLogTail(8000);
                RefreshStatus();
            }
            catch (Exception ex)
            {
                MessageBox.Show(this, "启动失败：" + ex.Message, "错误", MessageBoxButtons.OK, MessageBoxIcon.Error);
                Log("启动异常：" + ex);
            }
        }

        private void StopService()
        {
            AppConfig c = CollectConfig();
            int port;
            int.TryParse(c.Port, out port);

            // 1) 首选：停止本工具启动的进程树（cmd -> basalt -> python -> 引擎）
            if (serverProcess != null && !serverProcess.HasExited)
            {
                int rootPid = serverProcess.Id;
                Log("正在停止本工具启动的服务进程树（根 PID " + rootPid + "）…");
                KillProcessTree(rootPid);
                Log("已发送结束指令（taskkill /T /F）。");
                ScheduleRefresh(1500);
                return;
            }

            // 2) 服务从外部（终端等）启动：用 WMI 按命令行精确识别 Basalt 启动器，确认后再杀
            int extPid = BasaltProcessFinder.FindExternalLauncherPid(c.Model);
            if (extPid > 0)
            {
                ProcInfo pi = BasaltProcessFinder.TryGetProcess(extPid);
                DialogResult r = MessageBox.Show(this,
                    "检测到一个不是由本工具启动的 Basalt 服务：\n\n" +
                    (pi != null ? pi.CommandLine : ("PID " + extPid)) +
                    "\n\n将结束该进程及其全部子进程。\n确定停止吗？",
                    "确认停止外部 Basalt 服务", MessageBoxButtons.YesNo, MessageBoxIcon.Warning);
                if (r != DialogResult.Yes)
                {
                    Log("已取消停止。");
                    return;
                }
                Log("正在停止外部 Basalt 服务（PID " + extPid + "）及其进程树…");
                KillProcessTree(extPid);
                Log("已发送结束指令。");
                ScheduleRefresh(1500);
                return;
            }

            // 3) 没找到 Basalt 进程：绝不按端口乱杀（同端口可能是 node 代理等无关程序）
            int listenerPid = FindLoopbackListenerPid(port);
            if (listenerPid > 0)
            {
                string who = DescribePid(listenerPid);
                MessageBox.Show(this,
                    "端口 " + port + " 的监听进程是 " + who + "，但没有匹配到 Basalt 服务进程。\n\n" +
                    "为避免误杀其他程序（例如 node 代理），本工具不会结束它。\n" +
                    "如果 Basalt 是在终端窗口里启动的，请在该窗口按 Ctrl+C 或关闭该窗口。",
                    "未找到 Basalt，已跳过停止", MessageBoxButtons.OK, MessageBoxIcon.Information);
                Log("端口 " + port + " 由 " + who + " 占用，但未匹配到 Basalt 进程，跳过停止以免误杀。");
            }
            else
            {
                Log("没有检测到运行中的 Basalt 服务或端口监听。");
            }
            ScheduleRefresh(800);
        }

        private void ScheduleRefresh(int delayMs)
        {
            Task.Run(delegate
            {
                Thread.Sleep(delayMs);
                try { BeginInvoke((MethodInvoker)RefreshStatus); } catch { }
            });
        }

        private static string DescribePid(int pid)
        {
            if (pid <= 0) return "";
            try
            {
                Process p = Process.GetProcessById(pid);
                return p.ProcessName + " (PID " + pid + ")";
            }
            catch
            {
                return "PID " + pid;
            }
        }

        private static void KillProcessTree(int pid)
        {
            try
            {
                ProcessStartInfo psi = new ProcessStartInfo();
                psi.FileName = Path.Combine(Environment.SystemDirectory, "taskkill.exe");
                psi.Arguments = "/PID " + pid + " /T /F";
                psi.UseShellExecute = false;
                psi.CreateNoWindow = true;
                psi.RedirectStandardOutput = true;
                psi.RedirectStandardError = true;
                using (Process p = Process.Start(psi))
                {
                    p.StandardOutput.ReadToEnd();
                    p.StandardError.ReadToEnd();
                    if (!p.WaitForExit(10000)) { try { p.Kill(); } catch { } }
                }
            }
            catch { }
        }

        // ---------------- doctor 预检 ----------------
        private void RunDoctor()
        {
            if (busy) return;
            AppConfig c = CollectConfig();
            if (!ValidateForRun(c, true)) return;
            SaveUiToConfig();

            busy = true;
            btnDoctor.Enabled = false;
            btnStart.Enabled = false;
            Log("------------------------------------------------------------");
            Log("执行 doctor 预检：" + LaunchPlan.BuildDoctorArguments(c));

            string root = c.Root;
            string args = LaunchPlan.BuildDoctorArguments(c);

            Task.Run(delegate
            {
                string output;
                int code = -1;
                try
                {
                    ProcessStartInfo psi = new ProcessStartInfo();
                    psi.FileName = LaunchPlan.EngineExe(root);
                    psi.Arguments = args;
                    psi.WorkingDirectory = root;
                    psi.UseShellExecute = false;
                    psi.CreateNoWindow = true;
                    psi.RedirectStandardOutput = true;
                    psi.RedirectStandardError = true;
                    psi.StandardOutputEncoding = Encoding.UTF8;
                    psi.StandardErrorEncoding = Encoding.UTF8;
                    using (Process p = Process.Start(psi))
                    {
                        string outText = p.StandardOutput.ReadToEnd();
                        string errText = p.StandardError.ReadToEnd();
                        if (!p.WaitForExit(180000))
                        {
                            try { p.Kill(); } catch { }
                            output = "doctor 执行超过 180 秒，已终止。";
                        }
                        else
                        {
                            code = p.ExitCode;
                            output = outText;
                            if (!string.IsNullOrEmpty(errText)) output += Environment.NewLine + "[stderr]" + Environment.NewLine + errText;
                            output += Environment.NewLine + "[退出码] " + code + (code == 0 ? "（通过）" : "（发现问题，见上）");
                        }
                    }
                }
                catch (Exception ex)
                {
                    output = "doctor 执行失败：" + ex.Message;
                }

                try
                {
                    BeginInvoke((MethodInvoker)delegate
                    {
                        Log(output.TrimEnd());
                        busy = false;
                        btnDoctor.Enabled = true;
                        RefreshStatus();
                    });
                }
                catch { }
            });
        }

        // ---------------- 网页 / 日志 / 复制 ----------------
        private void OpenWeb()
        {
            AppConfig c = CollectConfig();
            int port;
            if (!int.TryParse(c.Port, out port)) port = 8080;
            string url = "http://127.0.0.1:" + port + "/";
            try
            {
                ProcessStartInfo psi = new ProcessStartInfo(url);
                psi.UseShellExecute = true;
                Process.Start(psi);
            }
            catch (Exception ex)
            {
                MessageBox.Show(this, "打开浏览器失败：" + ex.Message + "\n地址：" + url,
                    "错误", MessageBoxButtons.OK, MessageBoxIcon.Error);
            }
        }

        private void OpenLog()
        {
            string path = LaunchPlan.LogPath;
            if (!File.Exists(path))
            {
                MessageBox.Show(this, "还没有控制台日志文件：\n" + path +
                    "\n\n点“启动服务”后会自动生成。", "暂无日志", MessageBoxButtons.OK, MessageBoxIcon.Information);
                return;
            }
            try
            {
                Process.Start("notepad.exe", LaunchPlan.Q(path));
            }
            catch (Exception ex)
            {
                MessageBox.Show(this, "打开日志失败：" + ex.Message, "错误", MessageBoxButtons.OK, MessageBoxIcon.Error);
            }
        }

        private void OpenEngineLogDir()
        {
            string dir = Path.Combine(
                Environment.GetFolderPath(Environment.SpecialFolder.UserProfile),
                ".cache", "basalt");
            if (!Directory.Exists(dir))
            {
                MessageBox.Show(this, "引擎日志目录尚未生成：\n" + dir +
                    "\n\n成功启动过一次模型后才会出现（里面是 engine.log）。",
                    "目录不存在", MessageBoxButtons.OK, MessageBoxIcon.Information);
                return;
            }
            try
            {
                Process.Start("explorer.exe", LaunchPlan.Q(dir));
            }
            catch (Exception ex)
            {
                MessageBox.Show(this, "打开目录失败：" + ex.Message, "错误", MessageBoxButtons.OK, MessageBoxIcon.Error);
            }
        }

        private void CopyCommand()
        {
            AppConfig c = CollectConfig();
            if (!ValidateForRun(c, true)) return;
            string cmd = LaunchPlan.BuildDisplayCommand(c);
            try
            {
                Clipboard.SetText(cmd);
                Log("已复制命令到剪贴板：");
                Log(cmd);
                lblStatus.Text = "命令已复制到剪贴板";
            }
            catch (Exception ex)
            {
                MessageBox.Show(this, "复制失败：" + ex.Message, "错误", MessageBoxButtons.OK, MessageBoxIcon.Error);
            }
        }

        // ---------------- 状态轮询 ----------------
        private void RefreshStatus()
        {
            if (IsDisposed) return;
            int port;
            int.TryParse(txtPort.Text.Trim(), out port);

            string detail;
            HealthState hs = HealthProbe.Probe(port, out detail);
            bool procAlive = serverProcess != null && !serverProcess.HasExited;

            if (hs == HealthState.BasaltReady)
            {
                lblStatus.Text = "● Basalt 服务运行中    http://127.0.0.1:" + port +
                    "    （点“打开网页界面”访问）";
                lblStatus.ForeColor = Color.FromArgb(30, 120, 40);
            }
            else if (hs == HealthState.BasaltLoading)
            {
                lblStatus.Text = "● Basalt 已响应，模型加载中…    端口 " + port;
                lblStatus.ForeColor = Color.FromArgb(170, 110, 0);
            }
            else if (procAlive)
            {
                lblStatus.Text = "● 进程已启动，正在加载模型 / 等待端口 " + port + " …";
                lblStatus.ForeColor = Color.FromArgb(170, 110, 0);
            }
            else if (hs == HealthState.OtherService)
            {
                lblStatus.Text = "▲ 端口 " + port + " 上是其他 HTTP 服务（非 Basalt）；停止不会误杀它";
                lblStatus.ForeColor = Color.FromArgb(180, 70, 0);
            }
            else if (IsPortListening(port))
            {
                lblStatus.Text = "▲ 端口 " + port + " 被其他程序监听（无 Basalt 健康响应）";
                lblStatus.ForeColor = Color.FromArgb(180, 70, 0);
            }
            else
            {
                lblStatus.Text = "○ 服务未运行";
                lblStatus.ForeColor = Color.Gray;
            }

            btnStart.Enabled = !busy && !procAlive &&
                hs != HealthState.BasaltReady && hs != HealthState.BasaltLoading;
            btnStop.Enabled = !busy && (procAlive ||
                hs == HealthState.BasaltReady || hs == HealthState.BasaltLoading);

            if (serverProcess != null && serverProcess.HasExited && !exitNotified)
            {
                exitNotified = true;
                int code = 0;
                try { code = serverProcess.ExitCode; } catch { }
                Log("启动进程已退出（退出码 " + code + "）。如非主动停止，请点“查看控制台日志”查看原因，或先跑 doctor 检查。");
                ScheduleLogTail(300);
            }
        }

        private static bool IsPortListening(int port)
        {
            try
            {
                IPEndPoint[] endpoints = IPGlobalProperties.GetIPGlobalProperties().GetActiveTcpListeners();
                foreach (IPEndPoint ep in endpoints)
                {
                    if (ep.Port == port) return true;
                }
            }
            catch { }
            return false;
        }

        // 找端口对应的监听 PID：优先返回 127.0.0.1/[::1] 上的监听者（Basalt 只绑回环），
        // 避免同端口 0.0.0.0 上的 node 代理被当成目标。
        private static int FindLoopbackListenerPid(int port)
        {
            int anyPid = 0;
            try
            {
                ProcessStartInfo psi = new ProcessStartInfo();
                psi.FileName = Path.Combine(Environment.SystemDirectory, "netstat.exe");
                psi.Arguments = "-ano -p tcp";
                psi.UseShellExecute = false;
                psi.CreateNoWindow = true;
                psi.RedirectStandardOutput = true;
                psi.StandardOutputEncoding = Encoding.UTF8;
                using (Process p = Process.Start(psi))
                {
                    string all = p.StandardOutput.ReadToEnd();
                    p.WaitForExit(10000);
                    string suffix = ":" + port;
                    string[] lines = all.Split(new char[] { '\r', '\n' }, StringSplitOptions.RemoveEmptyEntries);
                    foreach (string line in lines)
                    {
                        string[] parts = line.Split(new char[0], StringSplitOptions.RemoveEmptyEntries);
                        if (parts.Length < 5 ||
                            !string.Equals(parts[0], "TCP", StringComparison.OrdinalIgnoreCase) ||
                            !parts[1].EndsWith(suffix, StringComparison.OrdinalIgnoreCase) ||
                            !string.Equals(parts[3], "LISTENING", StringComparison.OrdinalIgnoreCase)) continue;

                        int pid;
                        if (!int.TryParse(parts[parts.Length - 1], out pid)) continue;

                        if (parts[1].StartsWith("127.0.0.1:", StringComparison.OrdinalIgnoreCase) ||
                            parts[1].StartsWith("[::1]:", StringComparison.OrdinalIgnoreCase))
                        {
                            return pid;
                        }
                        if (anyPid == 0) anyPid = pid;
                    }
                }
            }
            catch { }
            return anyPid;
        }

        // ---------------- 日志输出 ----------------
        private void ScheduleLogTail(int delayMs)
        {
            Task.Run(delegate
            {
                Thread.Sleep(delayMs);
                string text = ReadLogTail(6000);
                if (string.IsNullOrEmpty(text)) return;
                try
                {
                    BeginInvoke((MethodInvoker)delegate
                    {
                        Log("----- 日志尾部 " + DateTime.Now.ToString("HH:mm:ss") + " -----");
                        Log(text.TrimEnd());
                    });
                }
                catch { }
            });
        }

        private static string ReadLogTail(int maxChars)
        {
            string path = LaunchPlan.LogPath;
            try
            {
                if (!File.Exists(path)) return "";
                using (FileStream fs = new FileStream(path, FileMode.Open, FileAccess.Read, FileShare.ReadWrite))
                {
                    long start = fs.Length > maxChars ? fs.Length - maxChars : 0;
                    fs.Seek(start, SeekOrigin.Begin);
                    byte[] buffer = new byte[fs.Length - start];
                    int read = fs.Read(buffer, 0, buffer.Length);
                    return Encoding.UTF8.GetString(buffer, 0, read);
                }
            }
            catch { return ""; }
        }

        private void Log(string text)
        {
            if (txtOutput.IsDisposed) return;
            txtOutput.AppendText((text ?? "") + Environment.NewLine);
        }
    }
}
