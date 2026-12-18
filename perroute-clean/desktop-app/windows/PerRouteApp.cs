using System;
using System.Diagnostics;
using System.Drawing;
using System.IO;
using System.Net;
using System.Text;
using System.Text.RegularExpressions;
using System.Threading;
using System.Windows.Forms;
using Microsoft.Win32;

namespace PerRouteDesktop
{
    internal sealed class HostContext : ApplicationContext
    {
        private readonly string _baseDir;
        private readonly string _stateDir;
        private readonly NotifyIcon _tray;
        private readonly ToolStripMenuItem _statusItem;
        private readonly ToolStripMenuItem _connectItem;
        private readonly ToolStripMenuItem _startupItem;
        private readonly System.Windows.Forms.Timer _pollTimer;
        private Process _daemonProcess;
        private Process _windowProcess;
        private bool _lastConnected;

        private const string RunRegPath = @"Software\Microsoft\Windows\CurrentVersion\Run";
        private const string RunValueName = "PerRouteDesktop";

        public HostContext()
        {
            _baseDir = AppDomain.CurrentDomain.BaseDirectory;
            _stateDir = Path.Combine(
                Environment.GetFolderPath(Environment.SpecialFolder.UserProfile),
                ".perroute-clean"
            );

            EnsureDaemonRunning();

            var menu = new ContextMenuStrip();
            _statusItem = new ToolStripMenuItem("PerRoute: Standby") { Enabled = false };
            menu.Items.Add(_statusItem);
            menu.Items.Add(new ToolStripSeparator());

            var openItem = new ToolStripMenuItem("Open Dashboard", null, (s, e) => OpenDashboardWindow());
            menu.Items.Add(openItem);

            _connectItem = new ToolStripMenuItem("Connect Shield", null, (s, e) => ToggleConnectionAsync());
            menu.Items.Add(_connectItem);

            _startupItem = new ToolStripMenuItem("Start on Windows Login", null, (s, e) => ToggleStartup())
            {
                Checked = IsStartupEnabled()
            };
            menu.Items.Add(_startupItem);

            menu.Items.Add(new ToolStripSeparator());
            menu.Items.Add(new ToolStripMenuItem("Quit & Restore Host", null, (s, e) => QuitCleanly()));

            Icon appIcon = null;
            try
            {
                appIcon = Icon.ExtractAssociatedIcon(Application.ExecutablePath);
            }
            catch { }

            _tray = new NotifyIcon
            {
                Icon = appIcon ?? SystemIcons.Shield,
                Text = "PerRoute — Zero-Leak Desktop",
                ContextMenuStrip = menu,
                Visible = true,
            };
            _tray.DoubleClick += (s, e) => OpenDashboardWindow();

            _pollTimer = new System.Windows.Forms.Timer { Interval = 3500 };
            _pollTimer.Tick += (s, e) => RefreshStatusSafe();
            _pollTimer.Start();

            OpenDashboardWindow();
            RefreshStatusSafe();
        }

        private int CurrentControlPort()
        {
            try
            {
                string stateFile = Path.Combine(_stateDir, "perroute-state.json");
                if (File.Exists(stateFile))
                {
                    string json = File.ReadAllText(stateFile, Encoding.UTF8);
                    var m = Regex.Match(json, @"""controlPort""\s*:\s*(\d+)");
                    int port;
                    if (m.Success && int.TryParse(m.Groups[1].Value, out port) && port > 0 && port <= 65535)
                    {
                        return port;
                    }
                }
            }
            catch { }
            return 17899;
        }

        private string CurrentToken()
        {
            try
            {
                string tokFile = Path.Combine(_stateDir, "control-token");
                if (File.Exists(tokFile))
                {
                    return File.ReadAllText(tokFile, Encoding.UTF8).Trim();
                }
            }
            catch { }
            return string.Empty;
        }

        private bool IsDaemonReachable(int port)
        {
            try
            {
                var req = (HttpWebRequest)WebRequest.Create("http://127.0.0.1:" + port + "/status");
                req.Timeout = 350;
                req.Proxy = null;
                using (var resp = (HttpWebResponse)req.GetResponse())
                {
                    return (int)resp.StatusCode > 0;
                }
            }
            catch (WebException ex)
            {
                return ex.Response != null;
            }
            catch
            {
                return false;
            }
        }

        private void EnsureDaemonRunning()
        {
            int port = CurrentControlPort();
            if (IsDaemonReachable(port)) return;

            string cli = Path.Combine(_baseDir, "perroute-cli.exe");
            if (!File.Exists(cli)) return;

            string xray = Path.Combine(_baseDir, "xray.exe");
            var args = new StringBuilder();
            args.Append("daemon --control-port ").Append(port);
            if (File.Exists(xray))
            {
                args.Append(" --core \"").Append(xray).Append('"');
            }

            try
            {
                _daemonProcess = Process.Start(new ProcessStartInfo
                {
                    FileName = cli,
                    Arguments = args.ToString(),
                    WorkingDirectory = _baseDir,
                    UseShellExecute = false,
                    CreateNoWindow = true,
                });

                for (int i = 0; i < 35; i++)
                {
                    if (IsDaemonReachable(port)) break;
                    Thread.Sleep(90);
                }
            }
            catch (Exception ex)
            {
                MessageBox.Show("Failed to start Egress daemon: " + ex.Message, "Egress", MessageBoxButtons.OK, MessageBoxIcon.Error);
            }
        }

        private void OpenDashboardWindow()
        {
            try
            {
                if (_windowProcess != null && !_windowProcess.HasExited)
                {
                    return;
                }
            }
            catch { }

            int port = CurrentControlPort();
            string tok = CurrentToken();
            string url = "http://127.0.0.1:" + port + "/ui/?token=" + Uri.EscapeDataString(tok);

            string profileDir = Path.Combine(
                Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData),
                "PerRoute",
                "desktop-ui"
            );
            Directory.CreateDirectory(profileDir);

            string browser = FindAppHostBrowser();
            if (!string.IsNullOrEmpty(browser))
            {
                string args = "--app=\"" + url + "\" --user-data-dir=\"" + profileDir + "\" --window-size=1140,740 --no-first-run --no-default-browser-check --no-proxy-server";
                try
                {
                    _windowProcess = Process.Start(new ProcessStartInfo
                    {
                        FileName = browser,
                        Arguments = args,
                        UseShellExecute = false,
                    });
                    return;
                }
                catch { }
            }

            try
            {
                Process.Start(new ProcessStartInfo { FileName = url, UseShellExecute = true });
            }
            catch { }
        }

        private static string FindAppHostBrowser()
        {
            string[] candidates =
            {
                Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ProgramFilesX86), @"Microsoft\Edge\Application\msedge.exe"),
                Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ProgramFiles), @"Microsoft\Edge\Application\msedge.exe"),
                Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ProgramFiles), @"Google\Chrome\Application\chrome.exe"),
                Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ProgramFilesX86), @"Google\Chrome\Application\chrome.exe"),
                Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ProgramFiles), @"BraveSoftware\Brave-Browser\Application\brave.exe"),
            };
            foreach (var p in candidates)
            {
                if (File.Exists(p)) return p;
            }
            return null;
        }

        private void ToggleConnectionAsync()
        {
            ThreadPool.QueueUserWorkItem(_ =>
            {
                CallDaemon("POST", _lastConnected ? "/disconnect" : "/connect", "{}");
                try
                {
                    _tray.ContextMenuStrip?.BeginInvoke((Action)RefreshStatusSafe);
                }
                catch { }
            });
        }

        private string CallDaemon(string method, string path, string body)
        {
            int port = CurrentControlPort();
            string tok = CurrentToken();
            var req = (HttpWebRequest)WebRequest.Create("http://127.0.0.1:" + port + path);
            req.Method = method;
            req.Timeout = 15000;
            req.Proxy = null;
            req.Headers["X-PerRoute-Token"] = tok;
            if (body != null)
            {
                byte[] bytes = Encoding.UTF8.GetBytes(body);
                req.ContentType = "application/json";
                req.ContentLength = bytes.Length;
                using (var s = req.GetRequestStream())
                {
                    s.Write(bytes, 0, bytes.Length);
                }
            }
            try
            {
                using (var resp = (HttpWebResponse)req.GetResponse())
                using (var sr = new StreamReader(resp.GetResponseStream(), Encoding.UTF8))
                {
                    return sr.ReadToEnd();
                }
            }
            catch
            {
                return null;
            }
        }

        private void RefreshStatusSafe()
        {
            ThreadPool.QueueUserWorkItem(_ =>
            {
                string json = CallDaemon("GET", "/status", null);
                if (string.IsNullOrEmpty(json)) return;

                bool connected = Regex.IsMatch(json, @"""connected""\s*:\s*true");
                bool protectedOk = Regex.IsMatch(json, @"""protected""\s*:\s*true");
                var ccMatch = Regex.Match(json, @"""country""\s*:\s*""([A-Z]{2})""");
                string cc = ccMatch.Success ? ccMatch.Groups[1].Value : "";

                try
                {
                    _tray.ContextMenuStrip?.BeginInvoke((Action)(() =>
                    {
                        _lastConnected = connected;
                        if (connected && protectedOk)
                        {
                            _statusItem.Text = string.IsNullOrEmpty(cc) ? "Egress: Protected" : "Egress: Protected (" + cc + ")";
                            _connectItem.Text = "Disconnect Shield";
                            _tray.Text = "Egress — Zero-Leak Shield Active";
                        }
                        else if (connected)
                        {
                            _statusItem.Text = "Egress: Connected (Check Audit)";
                            _connectItem.Text = "Disconnect Shield";
                            _tray.Text = "Egress — Review Leak Audit";
                        }
                        else
                        {
                            _statusItem.Text = "Egress: Standby";
                            _connectItem.Text = "Connect Shield";
                            _tray.Text = "Egress — Standby";
                        }
                    }));
                }
                catch { }
            });
        }

        private static bool IsStartupEnabled()
        {
            try
            {
                using (var key = Registry.CurrentUser.OpenSubKey(RunRegPath, false))
                {
                    return key?.GetValue(RunValueName) != null;
                }
            }
            catch
            {
                return false;
            }
        }

        private void ToggleStartup()
        {
            try
            {
                using (var key = Registry.CurrentUser.OpenSubKey(RunRegPath, true) ?? Registry.CurrentUser.CreateSubKey(RunRegPath))
                {
                    if (IsStartupEnabled())
                    {
                        key.DeleteValue(RunValueName, false);
                        _startupItem.Checked = false;
                    }
                    else
                    {
                        key.SetValue(RunValueName, "\"" + Application.ExecutablePath + "\"");
                        _startupItem.Checked = true;
                    }
                }
            }
            catch { }
        }

        private void QuitCleanly()
        {
            _pollTimer.Stop();
            _tray.Visible = false;
            CallDaemon("POST", "/disconnect", "{}");
            try
            {
                if (_windowProcess != null && !_windowProcess.HasExited) _windowProcess.CloseMainWindow();
            }
            catch { }
            try
            {
                if (_daemonProcess != null && !_daemonProcess.HasExited) _daemonProcess.Kill();
            }
            catch { }
            ExitThread();
        }
    }

    internal static class Program
    {
        [STAThread]
        private static void Main()
        {
            bool createdNew;
            using (var mutex = new Mutex(true, "PerRouteCleanDesktop_" + Environment.UserName, out createdNew))
            {
                if (!createdNew)
                {
                    MessageBox.Show("Egress is already running in the system tray.", "Egress", MessageBoxButtons.OK, MessageBoxIcon.Information);
                    return;
                }
                Application.EnableVisualStyles();
                Application.SetCompatibleTextRenderingDefault(false);
                Application.Run(new HostContext());
            }
        }
    }
}
