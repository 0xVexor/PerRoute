package app.perroute.service;

import app.perroute.util.Json;

import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.AtomicMoveNotSupportedException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.StandardCopyOption;
import java.time.Duration;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.Objects;
import java.util.concurrent.TimeUnit;
import java.util.regex.Matcher;
import java.util.regex.Pattern;

/**
 * Automatically synchronizes desktop and CLI proxy/timezone variables when PerRoute connects
 * and restores the host's previous environment on disconnect or crash recovery.
 */
public final class DesktopEnvironmentShield {
    @FunctionalInterface
    public interface CommandRunner {
        CommandResult run(Duration timeout, String... command) throws IOException, InterruptedException;
    }

    public record CommandResult(int exitCode, String output) { }

    private static final String BACKUP_FILE = "desktop-shield-backup.json";
    private static final String POSIX_SHIELD_FILE = "shell-shield.sh";
    private static final String POWERSHELL_SHIELD_FILE = "shell-shield.ps1";
    private static final String ENV_REG_KEY = "HKCU\\Environment";
    private static final String RUN_ONCE_KEY = "HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\RunOnce";
    private static final String RUN_ONCE_VALUE = "PerRouteRecover";
    private static final String NO_PROXY_VALUE = "localhost,127.0.0.1,::1,*.local";
    private static final String MARKER_START = "# >>> PerRoute desktop shield >>>";
    private static final String MARKER_END = "# <<< PerRoute desktop shield <<<";

    private static final List<String> PROXY_ENV_KEYS = List.of(
            "HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY", "NO_PROXY",
            "http_proxy", "https_proxy", "all_proxy", "no_proxy",
            "NODE_USE_ENV_PROXY"
    );

    private static final List<String> ALL_SHIELD_KEYS = List.of(
            "TZ", "LC_TIME",
            "HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY", "NO_PROXY",
            "http_proxy", "https_proxy", "all_proxy", "no_proxy",
            "NODE_USE_ENV_PROXY"
    );

    private static final List<String> WINDOWS_REG_KEYS = List.of(
            "TZ", "LC_TIME", "HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY", "NO_PROXY", "NODE_USE_ENV_PROXY"
    );

    private final Path dataDirectory;
    private final Path homeDirectory;
    private final Path backupFile;
    private final Path posixShieldFile;
    private final Path powerShellShieldFile;
    private final boolean windows;
    private final boolean mac;
    private final CommandRunner runner;

    public DesktopEnvironmentShield(Path dataDirectory) {
        this(dataDirectory,
                Path.of(System.getProperty("user.home", ".")),
                System.getProperty("os.name", ""),
                DesktopEnvironmentShield::executeCommand);
    }

    public DesktopEnvironmentShield(Path dataDirectory, Path homeDirectory, String osName, CommandRunner runner) {
        this.dataDirectory = Objects.requireNonNull(dataDirectory, "dataDirectory").toAbsolutePath().normalize();
        this.homeDirectory = Objects.requireNonNull(homeDirectory, "homeDirectory").toAbsolutePath().normalize();
        String normalizedOs = osName == null ? "" : osName.trim().toLowerCase(Locale.ROOT);
        this.windows = normalizedOs.equals("windows") || normalizedOs.startsWith("windows ");
        this.mac = normalizedOs.equals("mac os x") || normalizedOs.equals("darwin");
        this.runner = Objects.requireNonNull(runner, "runner");
        this.backupFile = this.dataDirectory.resolve(BACKUP_FILE);
        this.posixShieldFile = this.dataDirectory.resolve(POSIX_SHIELD_FILE);
        this.powerShellShieldFile = this.dataDirectory.resolve(POWERSHELL_SHIELD_FILE);
    }

    /** Strips proxy shield variables from PerRoute's own child processes so they never loop through themselves. */
    public static void stripProxyEnvironment(Map<String, String> environment) {
        if (environment == null) return;
        for (String key : PROXY_ENV_KEYS) {
            environment.remove(key);
        }
        environment.put("PERROUTE_DISABLE_SHIELD", "1");
    }

    public boolean hasPendingRestore() {
        return Files.isRegularFile(backupFile);
    }

    public synchronized void apply(GeoLocationMapper.Profile profile, boolean routeCliThroughLoopback)
            throws IOException, InterruptedException {
        GeoLocationMapper.Profile geo = profile == null ? GeoLocationMapper.DEFAULT : profile;
        Files.createDirectories(dataDirectory);

        Map<String, String> targetValues = buildShieldValues(geo, routeCliThroughLoopback);
        Map<String, Object> backup = loadOrInitializeBackup();
        captureBaseline(backup, targetValues.keySet());
        writeAtomically(backupFile, Json.stringify(backup));

        writeShellScripts(targetValues, null);
        ensureShellProfileHooks();

        if (mac) {
            applyLaunchctl(targetValues);
        } else if (windows) {
            applyWindowsEnvironment(targetValues);
            registerWindowsRecovery();
            notifyWindowsEnvironment();
        }
    }

    public synchronized void restore() throws IOException, InterruptedException {
        Map<String, Object> backup = Files.isRegularFile(backupFile) ? readBackup() : Map.of();
        Map<String, Object> envBackup = objectMap(backup.get("env"));

        writeShellScripts(Map.of(), envBackup);

        if (mac) {
            restoreLaunchctl(envBackup);
        } else if (windows) {
            restoreWindowsEnvironment(envBackup);
            notifyWindowsEnvironment();
        }

        Files.deleteIfExists(backupFile);
        if (windows && !Files.isRegularFile(dataDirectory.resolve("system-proxy-backup.json"))) {
            unregisterWindowsRecovery();
        }
    }

    private Map<String, String> buildShieldValues(GeoLocationMapper.Profile geo, boolean routeCliThroughLoopback) {
        Map<String, String> values = new LinkedHashMap<>();
        values.put("TZ", GeoLocationMapper.safeTimezone(geo.timezone()));
        values.put("LC_TIME", toPosixLocale(geo.locale()));
        if (routeCliThroughLoopback) {
            String httpProxy = "http://127.0.0.1:" + AppProxyLauncher.HTTP_PORT;
            String socksProxy = "socks5h://127.0.0.1:" + AppProxyLauncher.SOCKS_PORT;
            values.put("HTTP_PROXY", httpProxy);
            values.put("HTTPS_PROXY", httpProxy);
            values.put("ALL_PROXY", socksProxy);
            values.put("NO_PROXY", NO_PROXY_VALUE);
            values.put("http_proxy", httpProxy);
            values.put("https_proxy", httpProxy);
            values.put("all_proxy", socksProxy);
            values.put("no_proxy", NO_PROXY_VALUE);
            values.put("NODE_USE_ENV_PROXY", "1");
        }
        return values;
    }

    private Map<String, Object> loadOrInitializeBackup() throws IOException {
        if (Files.isRegularFile(backupFile)) {
            return new LinkedHashMap<>(readBackup());
        }
        Map<String, Object> root = new LinkedHashMap<>();
        root.put("version", 1);
        root.put("env", new LinkedHashMap<String, Object>());
        return root;
    }

    private Map<String, Object> readBackup() throws IOException {
        try {
            return Json.object(Files.readString(backupFile, StandardCharsets.UTF_8));
        } catch (RuntimeException error) {
            throw new IOException("Corrupt desktop shield backup file: " + backupFile, error);
        }
    }

    private void captureBaseline(Map<String, Object> backup, java.util.Collection<String> keys)
            throws IOException, InterruptedException {
        Map<String, Object> env = new LinkedHashMap<>(objectMap(backup.get("env")));
        if (mac) {
            for (String key : ALL_SHIELD_KEYS) {
                if (env.containsKey(key)) continue;
                env.put(key, readLaunchctlEntry(key));
            }
        } else if (windows) {
            for (String key : WINDOWS_REG_KEYS) {
                if (!keys.contains(key) && !env.containsKey(key)) continue;
                if (env.containsKey(key)) continue;
                env.put(key, readWindowsRegValue(key));
            }
        }
        backup.put("env", env);
    }

    private void writeShellScripts(Map<String, String> activeValues, Map<String, Object> restoreBackup)
            throws IOException {
        writeAtomically(posixShieldFile, renderPosixShield(activeValues, restoreBackup));
        writeAtomically(powerShellShieldFile, renderPowerShellShield(activeValues, restoreBackup));
    }

    private String renderPosixShield(Map<String, String> activeValues, Map<String, Object> restoreBackup) {
        StringBuilder out = new StringBuilder();
        out.append("# Generated automatically by PerRoute.\n");
        out.append("if [ -n \"${PERROUTE_DISABLE_SHIELD:-}\" ]; then\n");
        out.append("    return 0 2>/dev/null || exit 0\n");
        out.append("fi\n");

        if (!activeValues.isEmpty()) {
            for (var entry : activeValues.entrySet()) {
                out.append("export ").append(entry.getKey()).append("='")
                        .append(escapeSingleQuotes(entry.getValue())).append("'\n");
            }
            for (String key : ALL_SHIELD_KEYS) {
                if (!activeValues.containsKey(key)) {
                    out.append("unset ").append(key).append(" 2>/dev/null || true\n");
                }
            }
            out.append("export _PERROUTE_SHIELD_ACTIVE=1\n");
            return out.toString();
        }

        out.append("if [ -n \"${_PERROUTE_SHIELD_ACTIVE:-}\" ]; then\n");
        List<String> toUnset = new ArrayList<>();
        for (String key : ALL_SHIELD_KEYS) {
            Map<String, Object> entry = restoreBackup == null ? Map.of() : objectMap(restoreBackup.get(key));
            if (Boolean.TRUE.equals(entry.get("present"))) {
                String data = String.valueOf(entry.getOrDefault("data", ""));
                out.append("    export ").append(key).append("='")
                        .append(escapeSingleQuotes(data)).append("'\n");
            } else {
                toUnset.add(key);
            }
        }
        if (!toUnset.isEmpty()) {
            out.append("    unset ").append(String.join(" ", toUnset)).append(" 2>/dev/null || true\n");
        }
        out.append("    unset _PERROUTE_SHIELD_ACTIVE 2>/dev/null || true\n");
        out.append("fi\n");
        return out.toString();
    }

    private String renderPowerShellShield(Map<String, String> activeValues, Map<String, Object> restoreBackup) {
        StringBuilder out = new StringBuilder();
        out.append("# Generated automatically by PerRoute.\n");
        out.append("if ($env:PERROUTE_DISABLE_SHIELD) { return }\n");

        if (!activeValues.isEmpty()) {
            for (var entry : activeValues.entrySet()) {
                out.append("$env:").append(entry.getKey()).append(" = '")
                        .append(escapePowerShellSingleQuotes(entry.getValue())).append("'\n");
            }
            for (String key : ALL_SHIELD_KEYS) {
                if (!activeValues.containsKey(key)) {
                    out.append("Remove-Item -Path 'Env:\\").append(key).append("' -ErrorAction SilentlyContinue\n");
                }
            }
            out.append("$global:_PerRouteShieldActive = $true\n");
            return out.toString();
        }

        out.append("if ($global:_PerRouteShieldActive) {\n");
        for (String key : ALL_SHIELD_KEYS) {
            Map<String, Object> entry = restoreBackup == null ? Map.of() : objectMap(restoreBackup.get(key));
            if (Boolean.TRUE.equals(entry.get("present"))) {
                String data = String.valueOf(entry.getOrDefault("data", ""));
                out.append("    $env:").append(key).append(" = '")
                        .append(escapePowerShellSingleQuotes(data)).append("'\n");
            } else {
                out.append("    Remove-Item -Path 'Env:\\").append(key).append("' -ErrorAction SilentlyContinue\n");
            }
        }
        out.append("    $global:_PerRouteShieldActive = $false\n");
        out.append("}\n");
        return out.toString();
    }

    private void ensureShellProfileHooks() throws IOException {
        if (mac) {
            String block = posixProfileBlock();
            upsertGuardedBlock(homeDirectory.resolve(".zshenv"), block);
            upsertGuardedBlock(homeDirectory.resolve(".zshrc"), block);
            upsertIfExists(homeDirectory.resolve(".bashrc"), block);
            upsertIfExists(homeDirectory.resolve(".bash_profile"), block);
        } else if (windows) {
            String psBlock = powerShellProfileBlock();
            Path documents = homeDirectory.resolve("Documents");
            if (Files.isDirectory(documents)) {
                upsertGuardedBlock(documents.resolve("PowerShell").resolve("Microsoft.PowerShell_profile.ps1"), psBlock);
                upsertGuardedBlock(documents.resolve("WindowsPowerShell").resolve("Microsoft.PowerShell_profile.ps1"), psBlock);
            }
            String posixBlock = posixProfileBlock();
            upsertIfExists(homeDirectory.resolve(".bashrc"), posixBlock);
            upsertIfExists(homeDirectory.resolve(".bash_profile"), posixBlock);
            upsertIfExists(homeDirectory.resolve(".zshrc"), posixBlock);
            upsertIfExists(homeDirectory.resolve(".zshenv"), posixBlock);
        }
    }

    private String posixProfileBlock() {
        String scriptPath = escapeSingleQuotes(posixShieldFile.toString());
        return MARKER_START + "\n"
                + "_perroute_shield_sync() { [ -r '" + scriptPath + "' ] && . '" + scriptPath + "'; }\n"
                + "_perroute_shield_sync\n"
                + "if [ -n \"${ZSH_VERSION:-}\" ]; then\n"
                + "    case \" ${precmd_functions[*]-} \" in\n"
                + "        *\" _perroute_shield_sync \"*) ;;\n"
                + "        *) precmd_functions+=(_perroute_shield_sync) ;;\n"
                + "    esac\n"
                + "elif [ -n \"${BASH_VERSION:-}\" ]; then\n"
                + "    case \";${PROMPT_COMMAND:-};\" in\n"
                + "        *\";_perroute_shield_sync;\"*) ;;\n"
                + "        *) PROMPT_COMMAND=\"_perroute_shield_sync${PROMPT_COMMAND:+;$PROMPT_COMMAND}\" ;;\n"
                + "    esac\n"
                + "fi\n"
                + MARKER_END + "\n";
    }

    private String powerShellProfileBlock() {
        String scriptPath = escapePowerShellSingleQuotes(powerShellShieldFile.toString());
        return MARKER_START + "\n"
                + "if (Test-Path '" + scriptPath + "') { . '" + scriptPath + "' }\n"
                + "if (-not $global:_PerRoutePromptWrapped) {\n"
                + "    $global:_PerRoutePromptWrapped = $true\n"
                + "    $global:_PerRoutePrevPrompt = $function:prompt\n"
                + "    function global:prompt {\n"
                + "        if (Test-Path '" + scriptPath + "') { . '" + scriptPath + "' }\n"
                + "        if ($global:_PerRoutePrevPrompt) { & $global:_PerRoutePrevPrompt } else { \"PS $($executionContext.SessionState.Path.CurrentLocation)$('>' * ($nestedPromptLevel + 1)) \" }\n"
                + "    }\n"
                + "}\n"
                + MARKER_END + "\n";
    }

    private static void upsertIfExists(Path file, String block) throws IOException {
        if (Files.isRegularFile(file)) {
            upsertGuardedBlock(file, block);
        }
    }

    private static void upsertGuardedBlock(Path file, String block) throws IOException {
        if (file.getParent() != null) Files.createDirectories(file.getParent());
        String existing = Files.isRegularFile(file) ? Files.readString(file, StandardCharsets.UTF_8) : "";
        String updated = replaceOrAppendBlock(existing, block);
        if (!updated.equals(existing)) {
            writeAtomically(file, updated);
        }
    }

    private static String replaceOrAppendBlock(String existing, String block) {
        int start = existing.indexOf(MARKER_START);
        int end = start >= 0 ? existing.indexOf(MARKER_END, start) : -1;
        if (start >= 0 && end >= start) {
            int afterEnd = end + MARKER_END.length();
            if (afterEnd < existing.length() && existing.charAt(afterEnd) == '\r') afterEnd++;
            if (afterEnd < existing.length() && existing.charAt(afterEnd) == '\n') afterEnd++;
            return existing.substring(0, start) + block + existing.substring(afterEnd);
        }
        StringBuilder out = new StringBuilder(existing);
        if (!existing.isEmpty() && !existing.endsWith("\n")) {
            out.append('\n');
        }
        out.append(block);
        return out.toString();
    }

    private Map<String, Object> readLaunchctlEntry(String key) throws IOException, InterruptedException {
        Map<String, Object> entry = new LinkedHashMap<>();
        CommandResult result = runner.run(Duration.ofSeconds(3), "launchctl", "getenv", key);
        String value = result.exitCode() == 0 ? stripTrailingNewlines(result.output()) : "";
        if (result.exitCode() == 0 && !value.isEmpty()) {
            entry.put("present", true);
            entry.put("type", "LAUNCHCTL");
            entry.put("data", value);
        } else {
            entry.put("present", false);
        }
        return entry;
    }

    private void applyLaunchctl(Map<String, String> values) throws IOException, InterruptedException {
        for (var entry : values.entrySet()) {
            runner.run(Duration.ofSeconds(3), "launchctl", "setenv", entry.getKey(), entry.getValue());
        }
        for (String key : ALL_SHIELD_KEYS) {
            if (!values.containsKey(key)) {
                runner.run(Duration.ofSeconds(3), "launchctl", "unsetenv", key);
            }
        }
    }

    private void restoreLaunchctl(Map<String, Object> envBackup) throws IOException, InterruptedException {
        for (String key : ALL_SHIELD_KEYS) {
            Map<String, Object> entry = objectMap(envBackup.get(key));
            if (Boolean.TRUE.equals(entry.get("present"))) {
                String data = String.valueOf(entry.getOrDefault("data", ""));
                runner.run(Duration.ofSeconds(3), "launchctl", "setenv", key, data);
            } else {
                runner.run(Duration.ofSeconds(3), "launchctl", "unsetenv", key);
            }
        }
    }

    private Map<String, Object> readWindowsRegValue(String name) throws IOException, InterruptedException {
        CommandResult result = runner.run(Duration.ofSeconds(5), "reg.exe", "query", ENV_REG_KEY, "/v", name);
        Map<String, Object> value = new LinkedHashMap<>();
        if (result.exitCode() != 0) {
            value.put("present", false);
            return value;
        }
        Pattern pattern = Pattern.compile("(?im)^\\s*" + Pattern.quote(name) + "\\s+(REG_[A-Z0-9_]+)\\s+(.*)$");
        Matcher matcher = pattern.matcher(result.output());
        if (!matcher.find()) {
            value.put("present", false);
            return value;
        }
        value.put("present", true);
        value.put("type", matcher.group(1));
        value.put("data", matcher.group(2).strip());
        return value;
    }

    private void applyWindowsEnvironment(Map<String, String> values) throws IOException, InterruptedException {
        for (String key : WINDOWS_REG_KEYS) {
            String value = values.get(key);
            if (value == null) {
                deleteWindowsRegValue(key);
            } else {
                writeWindowsRegValue(key, "REG_SZ", value);
            }
        }
    }

    private void restoreWindowsEnvironment(Map<String, Object> envBackup) throws IOException, InterruptedException {
        for (String key : WINDOWS_REG_KEYS) {
            Map<String, Object> entry = objectMap(envBackup.get(key));
            if (!Boolean.TRUE.equals(entry.get("present"))) {
                deleteWindowsRegValue(key);
                continue;
            }
            String type = String.valueOf(entry.getOrDefault("type", "REG_SZ"));
            String data = String.valueOf(entry.getOrDefault("data", ""));
            writeWindowsRegValue(key, type, data);
        }
    }

    private void writeWindowsRegValue(String name, String type, String data) throws IOException, InterruptedException {
        CommandResult result = runner.run(Duration.ofSeconds(5), "reg.exe", "add", ENV_REG_KEY, "/v", name,
                "/t", type, "/d", data, "/f");
        if (result.exitCode() != 0) {
            throw new IOException("Could not update Windows environment variable " + name + ": " + result.output().strip());
        }
    }

    private void deleteWindowsRegValue(String name) throws IOException, InterruptedException {
        CommandResult result = runner.run(Duration.ofSeconds(5), "reg.exe", "delete", ENV_REG_KEY, "/v", name, "/f");
        if (result.exitCode() != 0 && !result.output().toLowerCase(Locale.ROOT).contains("unable to find")
                && !result.output().toLowerCase(Locale.ROOT).contains("not found")) {
            if (Boolean.TRUE.equals(readWindowsRegValue(name).get("present"))) {
                throw new IOException("Could not clear Windows environment variable " + name + ": " + result.output().strip());
            }
        }
    }

    private void registerWindowsRecovery() {
        try {
            String executable = ProcessHandle.current().info().command().orElse("");
            if (!executable.toLowerCase(Locale.ROOT).endsWith("perroute.exe")) return;
            runner.run(Duration.ofSeconds(5), "reg.exe", "add", RUN_ONCE_KEY, "/v", RUN_ONCE_VALUE,
                    "/t", "REG_SZ", "/d", "\"" + executable + "\" --recover", "/f");
        } catch (Exception error) {
            IssueLog.record("desktop-shield", "Could not register Windows environment RunOnce recovery", error);
        }
    }

    private void unregisterWindowsRecovery() {
        try {
            runner.run(Duration.ofSeconds(5), "reg.exe", "delete", RUN_ONCE_KEY, "/v", RUN_ONCE_VALUE, "/f");
        } catch (Exception error) {
            IssueLog.record("desktop-shield", "Could not remove Windows environment RunOnce recovery", error);
        }
    }

    private void notifyWindowsEnvironment() {
        String command = "$sig='[DllImport(\"user32.dll\",SetLastError=true,CharSet=CharSet.Auto)] public static extern IntPtr SendMessageTimeout(IntPtr h,uint m,UIntPtr w,string l,uint f,uint t,out UIntPtr r);';"
                + "Add-Type -MemberDefinition $sig -Name EnvNotify -Namespace PerRoute -ErrorAction SilentlyContinue;"
                + "$r=[UIntPtr]::Zero;"
                + "[PerRoute.EnvNotify]::SendMessageTimeout([IntPtr]0xffff,0x001A,[UIntPtr]::Zero,'Environment',2,1000,[ref]$r)|Out-Null";
        try {
            runner.run(Duration.ofSeconds(8), "powershell.exe", "-NoProfile", "-NonInteractive", "-Command", command);
        } catch (Exception error) {
            IssueLog.record("desktop-shield", "Could not broadcast Windows environment update", error);
        }
    }

    private static CommandResult executeCommand(Duration timeout, String... command)
            throws IOException, InterruptedException {
        Process process = new ProcessBuilder(command).redirectErrorStream(true).start();
        if (!process.waitFor(timeout.toMillis(), TimeUnit.MILLISECONDS)) {
            process.destroyForcibly();
            throw new IOException(command[0] + " timed out");
        }
        String output = new String(process.getInputStream().readAllBytes(), StandardCharsets.UTF_8);
        return new CommandResult(process.exitValue(), output);
    }

    private static String toPosixLocale(String bcp47Locale) {
        if (bcp47Locale == null || bcp47Locale.isBlank()) return "en_US.UTF-8";
        return bcp47Locale.trim().replace('-', '_') + ".UTF-8";
    }

    private static String escapeSingleQuotes(String value) {
        return value.replace("'", "'\"'\"'");
    }

    private static String escapePowerShellSingleQuotes(String value) {
        return value.replace("'", "''");
    }

    private static String stripTrailingNewlines(String text) {
        int end = text.length();
        while (end > 0 && (text.charAt(end - 1) == '\n' || text.charAt(end - 1) == '\r')) {
            end--;
        }
        return text.substring(0, end);
    }

    @SuppressWarnings("unchecked")
    private static Map<String, Object> objectMap(Object value) {
        return value instanceof Map<?, ?> map ? (Map<String, Object>) map : Map.of();
    }

    private static void writeAtomically(Path target, String text) throws IOException {
        if (target.getParent() != null) Files.createDirectories(target.getParent());
        Path temporary = target.resolveSibling(target.getFileName() + ".tmp");
        Files.writeString(temporary, text, StandardCharsets.UTF_8);
        try {
            Files.move(temporary, target, StandardCopyOption.REPLACE_EXISTING, StandardCopyOption.ATOMIC_MOVE);
        } catch (AtomicMoveNotSupportedException error) {
            Files.move(temporary, target, StandardCopyOption.REPLACE_EXISTING);
        }
    }
}
