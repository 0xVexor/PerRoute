package app.perroute;

import app.perroute.service.AppProxyLauncher;
import app.perroute.service.DesktopEnvironmentShield;
import app.perroute.service.GeoLocationMapper;

import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.Comparator;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;

/** Verifies automatic macOS and Windows desktop/CLI shield lifecycle without touching host configuration. */
public final class DesktopEnvironmentShieldTests {
    private static int assertions;

    public static void main(String[] args) throws Exception {
        testMacLifecycleAndIdempotency();
        testWindowsBackupRestoreAndNotification();
        testStripProxyEnvironment();
        testCliApplicationDetection();
        testMacParityCapabilities();
        System.out.println("Desktop environment shield tests passed (" + assertions + " assertions)");
    }

    private static void testMacLifecycleAndIdempotency() throws Exception {
        Path root = Files.createTempDirectory("perroute-shield-mac-");
        try {
            Path data = root.resolve("data");
            Path home = root.resolve("home");
            Files.createDirectories(home);
            Files.writeString(home.resolve(".zshrc"), "export EXISTING_VAR=1\n", StandardCharsets.UTF_8);

            List<List<String>> commands = new ArrayList<>();
            Map<String, String> fakeLaunchctl = new LinkedHashMap<>();
            fakeLaunchctl.put("TZ", "Asia/Tehran");

            DesktopEnvironmentShield.CommandRunner runner = (timeout, command) -> {
                List<String> args = List.of(command);
                commands.add(args);
                if (args.size() >= 3 && args.get(0).equals("launchctl")) {
                    if (args.get(1).equals("getenv")) {
                        String val = fakeLaunchctl.get(args.get(2));
                        return val == null
                                ? new DesktopEnvironmentShield.CommandResult(1, "")
                                : new DesktopEnvironmentShield.CommandResult(0, val + "\n");
                    }
                    if (args.get(1).equals("setenv") && args.size() >= 4) {
                        fakeLaunchctl.put(args.get(2), args.get(3));
                        return new DesktopEnvironmentShield.CommandResult(0, "");
                    }
                    if (args.get(1).equals("unsetenv")) {
                        fakeLaunchctl.remove(args.get(2));
                        return new DesktopEnvironmentShield.CommandResult(0, "");
                    }
                }
                return new DesktopEnvironmentShield.CommandResult(0, "");
            };

            var shield = new DesktopEnvironmentShield(data, home, "Mac OS X", runner);
            shield.apply(new GeoLocationMapper.Profile("America/Los_Angeles", "en-US", "en-US,en;q=0.9"), true);
            check(shield.hasPendingRestore(), "macOS apply should write atomic backup");
            check("America/Los_Angeles".equals(fakeLaunchctl.get("TZ")), "macOS launchctl TZ updated");
            check(("http://127.0.0.1:" + AppProxyLauncher.HTTP_PORT).equals(fakeLaunchctl.get("HTTP_PROXY")),
                    "macOS launchctl HTTP_PROXY set");
            check("1".equals(fakeLaunchctl.get("NODE_USE_ENV_PROXY")), "macOS NODE_USE_ENV_PROXY set");

            String zshenv = Files.readString(home.resolve(".zshenv"), StandardCharsets.UTF_8);
            String zshrc = Files.readString(home.resolve(".zshrc"), StandardCharsets.UTF_8);
            check(zshenv.contains("_perroute_shield_sync"), ".zshenv installs shell sync hook");
            check(zshrc.contains("EXISTING_VAR=1") && zshrc.contains("_perroute_shield_sync"), ".zshrc preserves existing lines");

            String shellScript = Files.readString(data.resolve("shell-shield.sh"), StandardCharsets.UTF_8);
            check(shellScript.contains("export TZ='America/Los_Angeles'"), "shell-shield.sh exports TZ");
            check(shellScript.contains("socks5h://127.0.0.1:" + AppProxyLauncher.SOCKS_PORT), "shell-shield.sh exports socks5h");

            // Re-applying with a new exit node should keep original TZ ("Asia/Tehran") in backup & avoid duplicating RC blocks.
            shield.apply(new GeoLocationMapper.Profile("Europe/Berlin", "de-DE", "de-DE,de;q=0.9"), true);
            String zshrcAfter = Files.readString(home.resolve(".zshrc"), StandardCharsets.UTF_8);
            check(countOccurrences(zshrcAfter, "# >>> PerRoute desktop shield >>>") == 1, "RC hook must remain idempotent");

            shield.restore();
            check(!shield.hasPendingRestore(), "Restore deletes backup file");
            check("Asia/Tehran".equals(fakeLaunchctl.get("TZ")), "Restore reverts pre-existing launchctl TZ");
            check(!fakeLaunchctl.containsKey("HTTP_PROXY"), "Restore removes PerRoute-added launchctl proxy vars");

            String restoredScript = Files.readString(data.resolve("shell-shield.sh"), StandardCharsets.UTF_8);
            check(restoredScript.contains("export TZ='Asia/Tehran'"), "Restored shell script reverts pre-existing TZ");
            check(restoredScript.contains("unset ") && restoredScript.contains("HTTP_PROXY"), "Restored shell script unsets added proxy vars");
        } finally {
            deleteTree(root);
        }
    }

    private static void testWindowsBackupRestoreAndNotification() throws Exception {
        Path root = Files.createTempDirectory("perroute-shield-win-");
        try {
            Path data = root.resolve("data");
            Path home = root.resolve("home");
            Path docsPs = home.resolve("Documents").resolve("PowerShell");
            Files.createDirectories(docsPs);

            Map<String, String[]> regEnv = new LinkedHashMap<>();
            regEnv.put("HTTP_PROXY", new String[] { "REG_SZ", "http://corp-proxy:8080" });
            List<String> executed = new ArrayList<>();

            DesktopEnvironmentShield.CommandRunner runner = (timeout, command) -> {
                String joined = String.join(" ", command);
                executed.add(joined);
                if (command.length >= 5 && command[0].equals("reg.exe") && command[1].equals("query")) {
                    String name = command[4];
                    String[] val = regEnv.get(name);
                    if (val == null) return new DesktopEnvironmentShield.CommandResult(1, "ERROR: not found");
                    return new DesktopEnvironmentShield.CommandResult(0,
                            "\r\nHKEY_CURRENT_USER\\Environment\r\n    " + name + "    " + val[0] + "    " + val[1] + "\r\n");
                }
                if (command.length >= 9 && command[0].equals("reg.exe") && command[1].equals("add")
                        && command[2].equals("HKCU\\Environment")) {
                    regEnv.put(command[4], new String[] { command[6], command[8] });
                    return new DesktopEnvironmentShield.CommandResult(0, "");
                }
                if (command.length >= 6 && command[0].equals("reg.exe") && command[1].equals("delete")
                        && command[2].equals("HKCU\\Environment")) {
                    regEnv.remove(command[4]);
                    return new DesktopEnvironmentShield.CommandResult(0, "");
                }
                return new DesktopEnvironmentShield.CommandResult(0, "");
            };

            var shield = new DesktopEnvironmentShield(data, home, "Windows 11", runner);
            shield.apply(new GeoLocationMapper.Profile("America/New_York", "en-US", "en-US,en;q=0.9"), true);
            check("America/New_York".equals(regEnv.get("TZ")[1]), "Windows registry TZ updated");
            check(("http://127.0.0.1:" + AppProxyLauncher.HTTP_PORT).equals(regEnv.get("HTTP_PROXY")[1]),
                    "Windows registry HTTP_PROXY updated");
            check(Files.readString(docsPs.resolve("Microsoft.PowerShell_profile.ps1")).contains("shell-shield.ps1"),
                    "Windows PowerShell profile hook installed");
            check(executed.stream().anyMatch(cmd -> cmd.contains("SendMessageTimeout")), "Windows environment change broadcast");

            shield.restore();
            check(!shield.hasPendingRestore(), "Windows restore removes backup file");
            check("http://corp-proxy:8080".equals(regEnv.get("HTTP_PROXY")[1]), "Windows restore puts back original HTTP_PROXY");
            check(!regEnv.containsKey("TZ"), "Windows restore deletes PerRoute-added TZ");
            check(Files.readString(data.resolve("shell-shield.ps1")).contains("http://corp-proxy:8080"),
                    "Restored PowerShell script restores pre-existing variable");
        } finally {
            deleteTree(root);
        }
    }

    private static void testStripProxyEnvironment() {
        Map<String, String> env = new LinkedHashMap<>();
        env.put("TZ", "America/Los_Angeles");
        env.put("HTTP_PROXY", "http://127.0.0.1:17891");
        env.put("HTTPS_PROXY", "http://127.0.0.1:17891");
        env.put("ALL_PROXY", "socks5h://127.0.0.1:17890");
        env.put("http_proxy", "http://127.0.0.1:17891");
        env.put("NODE_USE_ENV_PROXY", "1");

        DesktopEnvironmentShield.stripProxyEnvironment(env);
        check(!env.containsKey("HTTP_PROXY") && !env.containsKey("http_proxy"), "Strips HTTP proxy vars");
        check(!env.containsKey("ALL_PROXY") && !env.containsKey("NODE_USE_ENV_PROXY"), "Strips ALL_PROXY and NODE_USE_ENV_PROXY");
        check("1".equals(env.get("PERROUTE_DISABLE_SHIELD")), "Marks child environment with disable flag");
        check("America/Los_Angeles".equals(env.get("TZ")), "Preserves timezone");
    }

    private static void testCliApplicationDetection() {
        check(AppProxyLauncher.containsCliOrEditorApplication(List.of("/Applications/Claude.app")), "Detects macOS Claude.app");
        check(AppProxyLauncher.containsCliOrEditorApplication(List.of("C:\\Users\\x\\AppData\\Local\\Programs\\cursor\\Cursor.exe")),
                "Detects Windows Cursor");
        check(AppProxyLauncher.containsCliOrEditorApplication(List.of("bundle:com.apple.Terminal")), "Detects macOS Terminal bundle");
        check(!AppProxyLauncher.containsCliOrEditorApplication(List.of("/Applications/Google Chrome.app")),
                "Plain browser does not trigger per-app CLI global env injection");
    }

    private static void testMacParityCapabilities() throws Exception {
        Path root = Files.createTempDirectory("perroute-mac-parity-");
        try {
            var mac = app.perroute.platform.bootstrap.PlatformBootstrap.forOs("Mac OS X", root).connections();
            check(mac.supportsWorkspaces(), "macOS supports workspaces");
            check(mac.supportsDesktopEnvironmentShield(), "macOS supports desktop/CLI shield");
            check(mac.supportsLocalNetworks(), "macOS supports local networks");
            check(mac.supportsHealthReports(), "macOS supports health reports");
            check(mac.supportsRecoveryScreen(), "macOS supports recovery screen");
            check(mac.supportsUpdateCheck(), "macOS supports update check");
            check(mac.supportsResourceSaving(), "macOS supports resource saving");
            check(mac.supportsLanBridge(), "macOS supports LAN Bridge");
            check(mac.supportsRecipeImport(), "macOS supports Recipe import");
            check(mac.capabilities().backupRestore(), "macOS supports backup and restore");
            check(!mac.capabilities().networkRecovery(), "macOS keeps Windows networkRecovery flag isolated");
        } finally {
            deleteTree(root);
        }
    }

    private static int countOccurrences(String haystack, String needle) {
        int count = 0;
        int index = 0;
        while ((index = haystack.indexOf(needle, index)) >= 0) {
            count++;
            index += needle.length();
        }
        return count;
    }

    private static void check(boolean condition, String message) {
        if (!condition) throw new AssertionError(message);
        assertions++;
    }

    private static void deleteTree(Path root) throws IOException {
        try (var stream = Files.walk(root)) {
            stream.sorted(Comparator.reverseOrder()).forEach(path -> {
                try { Files.deleteIfExists(path); } catch (IOException ignored) { }
            });
        }
    }
}
