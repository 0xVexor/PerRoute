package app.perroute.platform.macos;

import app.perroute.backend.api.*;
import app.perroute.model.ApplicationIdentity;
import app.perroute.backend.core.NetworkDiagnostics;
import app.perroute.gateway.AppGateway;
import app.perroute.gateway.GatewayConnection;
import app.perroute.service.IsolatedCore;
import app.perroute.service.ProxyHealthCheck;
import app.perroute.service.XrayConfigGenerator;
import app.perroute.service.XrayProcessManager;
import app.perroute.service.XrayRuntime;
import app.perroute.service.XrayStatsReader;
import java.nio.file.Files;
import java.nio.file.LinkOption;
import java.nio.file.Path;
import java.io.IOException;
import java.io.UncheckedIOException;
import java.util.concurrent.CopyOnWriteArrayList;
import app.perroute.platform.macos.routing.MacPerAppRouting;
import app.perroute.platform.macos.routing.MacTunSessionClient;
import java.util.List;
import java.util.Map;
import java.util.function.Consumer;

/** Owns its local Xray child and an optional, explicitly wired system-proxy lifecycle. */
public final class MacConnectionBackend implements ConnectionBackend, StartupRecovery {
    private final BackendCapabilities capabilities;
    private final MacApplicationCatalog catalog;
    private final MacApplicationFamilies families;
    private final List<Consumer<String>> logs = new CopyOnWriteArrayList<>();
    private final List<Consumer<GatewayConnection>> connections = new CopyOnWriteArrayList<>();
    private final AppGateway gateway = new AppGateway(value -> connections.forEach(listener -> listener.accept(value)),
            line -> logs.forEach(listener -> listener.accept(line)));
    private final MacPerAppRouting perApp;
    private final app.perroute.platform.macos.proxy.MacSystemProxyLifecycle systemProxy;
    private final XrayRuntime runtime;
    private final Path data;
    private final XrayProcessManager process;
    private final app.perroute.service.DesktopEnvironmentShield desktopShield;
    private volatile boolean desktopShieldEnabled;
    private final NetworkDiagnostics diagnostics = new NetworkDiagnostics();

    public MacConnectionBackend(XrayRuntime runtime, Path data) { this(runtime, data, false); }
    public MacConnectionBackend(XrayRuntime runtime, Path data, boolean persistent) {
        this(runtime, data, persistent, null);
    }
    public MacConnectionBackend(XrayRuntime runtime, Path data, boolean persistent,
                                app.perroute.platform.macos.proxy.MacSystemProxyLifecycle systemProxy) {
        this(runtime,data,persistent,systemProxy,null);
    }
    public MacConnectionBackend(XrayRuntime runtime, Path data, boolean persistent,
            app.perroute.platform.macos.proxy.MacSystemProxyLifecycle systemProxy, MacTunSessionClient session) {
        this(runtime,data,persistent,systemProxy,session,MacApplicationCatalog.system());
    }
    public MacConnectionBackend(XrayRuntime runtime, Path data, boolean persistent,
            app.perroute.platform.macos.proxy.MacSystemProxyLifecycle systemProxy, MacTunSessionClient session,
            MacApplicationCatalog catalog) {
        this.catalog = java.util.Objects.requireNonNull(catalog);
        this.families = new MacApplicationFamilies(catalog);
        if (session != null && (!persistent || systemProxy == null))
            throw new IllegalArgumentException("Per-app routing requires durable state and proxy recovery");
        perApp = session == null ? null : new MacPerAppRouting(session,gateway,families::bindings);
        if (systemProxy != null && !persistent) throw new IllegalArgumentException("System proxy requires durable recovery state");
        this.systemProxy = systemProxy;
        capabilities = perApp != null ? BackendCapabilities.macosPerApp() : systemProxy != null ? BackendCapabilities.macosSystemProxy()
                : persistent ? BackendCapabilities.macosLocal() : BackendCapabilities.macosLocalPreview();
        if (runtime.target() == XrayRuntime.Target.WINDOWS_X64) throw new IllegalArgumentException("Darwin runtime required");
        this.runtime = runtime;
        this.data = java.util.Objects.requireNonNull(data);
        this.process = new XrayProcessManager(runtime, data);
        this.desktopShield = new app.perroute.service.DesktopEnvironmentShield(this.data);
    }

    public MacConnectionBackend withDesktopShield(boolean enabled) {
        this.desktopShieldEnabled = enabled;
        return this;
    }

    @Override public BackendCapabilities capabilities() { return capabilities; }
    @Override public boolean supportsWorkspaces() { return true; }
    @Override public boolean supportsLocalNetworks() { return true; }
    @Override public boolean supportsHealthReports() { return desktopShieldEnabled; }
    @Override public boolean supportsRecoveryScreen() { return desktopShieldEnabled; }
    @Override public boolean supportsUpdateCheck() { return desktopShieldEnabled; }
    @Override public boolean supportsResourceSaving() { return desktopShieldEnabled; }
    @Override public boolean supportsLanBridge() { return true; }
    @Override public boolean supportsRecipeImport() { return true; }
    @Override public boolean bridgeFirewallReady(Path core, int firstPort, int lastPort) { return true; }
    @Override public void allowBridgeFirewall(Path core, int firstPort, int lastPort) { }
    @Override public String networkCategory(String address) { return "Private"; }
    @Override public List<app.perroute.localnet.LocalNetwork> localNetworks(boolean resolveNames) {
        return new app.perroute.localnet.LocalNetworkScanner().scan(
                app.perroute.localnet.LocalNetworkScanner.macDefaultGateways(),
                diagnostics.systemDnsServers(), resolveNames);
    }
    @Override public boolean systemResolves(String host) { return diagnostics.systemResolves(host); }
    @Override public Long directServerTime() { return diagnostics.directServerTime(); }
    @Override public boolean supportsDesktopEnvironmentShield() { return desktopShieldEnabled; }
    @Override public void applyDesktopShield(app.perroute.service.GeoLocationMapper.Profile profile, boolean routeCliThroughLoopback) throws Exception {
        if (desktopShieldEnabled) desktopShield.apply(profile, routeCliThroughLoopback);
    }
    @Override public void restoreDesktopShield() throws Exception {
        if (desktopShieldEnabled || desktopShield.hasPendingRestore()) desktopShield.restore();
    }
    @Override public IsolatedTunnel startIsolatedCore(String config, int socksPort) throws Exception {
        return startIsolatedCore(config, socksPort, line -> {});
    }
    @Override public IsolatedTunnel startIsolatedCore(String config, int socksPort, Consumer<String> onLine) throws Exception {
        var core = IsolatedCore.start(runtime, data, config, socksPort, onLine);
        return new IsolatedTunnel() {
            @Override public int socksPort() { return core.socksPort(); }
            @Override public boolean alive() { return core.alive(); }
            @Override public List<String> lastLines() { return core.lastLines(); }
            @Override public void close() { core.close(); }
        };
    }
    @Override public Process startProgram(List<String> command) throws Exception { return startProgram(command, Map.of()); }
    @Override public Process startProgram(List<String> command, Map<String, String> environment) throws Exception {
        Path executable = Path.of(command.getFirst());
        var builder = new ProcessBuilder(command).directory(executable.getParent() == null ? null : executable.getParent().toFile())
                .redirectErrorStream(true).redirectOutput(ProcessBuilder.Redirect.DISCARD);
        if (environment != null && !environment.isEmpty()) builder.environment().putAll(environment);
        return builder.start();
    }
    @Override public boolean profileInUse(Path profile) {
        return Files.exists(profile.resolve("SingletonLock"), LinkOption.NOFOLLOW_LINKS);
    }
    @Override public boolean coreReady() {
        try { runtime.requireExecutable(false); return true; } catch (java.io.IOException error) { return false; }
    }
    @Override public boolean perAppReady() { return perApp != null && coreReady(); }
    @Override public boolean requiresPerAppGateway() { return perApp != null; }
    @Override public boolean supportsPerAppKillSwitch() { return false; }
    @Override public String perAppReadinessMessage() { return "Install the matching signed PerRoute app, routing engine and background helper before using per-app mode."; }
    @Override public void prepareConnection() throws Exception {
        if (perApp != null) perApp.restore();
        if (desktopShield.hasPendingRestore()) desktopShield.restore();
    }
    @Override public boolean elevated() { return false; }
    @Override public void validate(String config, boolean tun) throws Exception { process.validate(config, tun); }
    @Override public void start(String config, boolean tun) throws Exception {
        process.start(config,tun);
        try { if (perApp != null) perApp.coreStarted(process.ownedProcessId()); }
        catch (Exception failure) { process.stop(); throw failure; }
    }
    @Override public void stop() throws Exception {
        if (perApp != null) perApp.coreStopping();
        process.stop();
        if (process.isRunning()) throw new IOException("The owned Xray process remains tracked; retry Disconnect before reconnecting");
    }
    @Override public boolean isRunning() { return process.isRunning(); }
    @Override public void addLogListener(Consumer<String> listener) { logs.add(listener); process.addLogListener(listener); }
    @Override public void addRunningListener(Consumer<Boolean> listener) { process.addStateListener(listener); }
    @Override public TunnelStatus checkTunnel(int port) {
        var result = new ProxyHealthCheck().check("127.0.0.1", port);
        return new TunnelStatus(result.success(), result.detail());
    }
    @Override public Map<String, Long> readInboundCounters() throws Exception { return new XrayStatsReader(runtime).readInboundCounters(); }
    @Override public RouteObservation lookupPublicAddress(Integer port) { return diagnostics.lookupPublicAddress(port); }
    @Override public List<String> systemDnsServers() { return diagnostics.systemDnsServers(); }
    @Override public String publicResolver() { return diagnostics.publicResolver(); }
    @Override public void stopGateway() {
        if (perApp == null) return;
        try { perApp.stopGateway(); } catch (IOException failure) { throw new UncheckedIOException(failure); }
    }
    @Override public boolean gatewayRunning() { return gateway.running(); }
    @Override public Map<String, AppGateway.Counters> gatewayCounters() { return gateway.counters(); }
    @Override public void addGatewayListener(Consumer<GatewayConnection> listener) { connections.add(listener); }
    @Override public void startGateway(List<AppGateway.Route> routes) throws Exception {
        if (perApp == null) throw unavailable("Per-app gateway");
        for (var route : routes) restoreApplication(route.applicationPath());
        perApp.startGateway(routes);
        long safari = perApp.safariBindingCount();
        logs.forEach(listener -> listener.accept("[Safari] " + app.perroute.service.BuildIdentity.displayVersion() +
                "; selected_routes=" + routes.size() + "; safari_bindings=" + safari +
                "; IPv4 TCP only; diagnostics subsystem=app.perroute.safari"));
    }
    @Override public void setGatewayLimits(String path, long down, long up) {
        if (perApp == null) throw unavailable("Per-app limits");
        gateway.setLimits(path,down,up);
    }
    @Override public void applyRuntimeChange(XrayConfigGenerator.RuntimeChange change, String newTag, String oldTag, String config) throws Exception {
        if (perApp == null) throw unavailable("Live route replacement");
        process.applyRuntimeChange(change.outbounds(),change.routing(),newTag,oldTag,config);
    }
    @Override public void stopOrphan() { throw unavailable("Orphan process recovery"); }
    @Override public void applySystemProxy() throws Exception {
        if (systemProxy == null) throw unavailable("System proxy");
        if (perApp != null) perApp.restore();
        if (!process.isRunning()) throw new java.io.IOException("The owned proxy engine must be running before applying system settings");
        for (int port : new int[]{app.perroute.service.AppProxyLauncher.HTTP_PORT, app.perroute.service.AppProxyLauncher.SOCKS_PORT}) {
            try (var socket = new java.net.Socket()) {
                socket.connect(new java.net.InetSocketAddress("127.0.0.1", port), 1000);
            }
        }
        systemProxy.apply();
        if (!process.isRunning()) {
            systemProxy.restore();
            throw new java.io.IOException("The proxy engine stopped while applying system settings");
        }
    }
    @Override public void restoreSystemProxy() throws Exception {
        if (systemProxy == null) throw unavailable("System proxy recovery");
        systemProxy.restore();
    }
    @Override public void verifySystemProxySession() throws Exception {
        if (systemProxy != null) systemProxy.verifySession();
    }
    @Override public void applyPerApp(List<String> apps) throws Exception { applyPerApp(apps,true,true); }
    @Override public void applyPerApp(List<String> apps, boolean bypassLan, boolean allowSetup) throws Exception {
        if (perApp == null) throw unavailable("Per-app routing");
        for (String app : apps) restoreApplication(app);
        systemProxy.restore();
        perApp.apply(apps,process.ownedProcessId(),allowSetup);
    }
    @Override public void restorePerApp() throws IOException {
        if (perApp == null) throw unavailable("Per-app recovery");
        perApp.restore();
    }
    @Override public void stopPerAppSidecar() throws IOException { restorePerApp(); }
    @Override public void verifyPerAppSession() throws IOException {
        if (perApp == null) throw unavailable("Per-app session");
        perApp.verify();
    }
    @Override public String selectApplication(String path) throws java.io.IOException {
        if (ApplicationIdentity.isMacFamily(path)) return families.validateSelection(path);
        String raw = ApplicationIdentity.path(path);
        if (raw == null || !raw.startsWith("/")) throw new java.io.IOException("Select a macOS executable from the application list.");
        Path executable = Path.of(raw).toRealPath();
        if (!java.nio.file.Files.isRegularFile(executable) || !java.nio.file.Files.isExecutable(executable))
            throw new java.io.IOException("Select an executable file, rather than its application folder.");
        return ApplicationIdentity.macExecutable(executable.toString());
    }
    @Override public String restoreApplication(String identity) throws java.io.IOException {
        if (!ApplicationIdentity.isMac(identity)) throw new java.io.IOException("Reselect this application on macOS; its old path cannot be migrated safely.");
        String resolved = selectApplication(identity);
        if (!resolved.equals(identity)) throw new java.io.IOException("The application's executable path changed. Select it again.");
        return resolved;
    }
    @Override public List<ApplicationDescriptor> installedApplications() {
        try { return applicationGroups().stream().map(ApplicationGroup::application).toList(); }
        catch (IOException failure) { throw new UncheckedIOException(failure); }
    }
    @Override public List<ApplicationDescriptor> runningApplications() {
        try { return MacApplicationGroups.running(catalog.installed(), catalog.running()).stream()
                .map(MacApplicationGroups::descriptor).map(ApplicationGroup::application).toList(); }
        catch (IOException failure) { throw new UncheckedIOException(failure); }
    }
    @Override public boolean supportsApplicationGrouping() { return true; }
    @Override public List<ApplicationGroup> applicationGroups() throws IOException {
        return MacApplicationGroups.installed(catalog.installed()).stream().map(MacApplicationGroups::descriptor).toList();
    }
    @Override public void validateApplicationSelection(List<String> identities) throws IOException {
        if (identities.isEmpty()) return;
        // Reuse exact-path expansion and overlap validation only. No gateway is started.
        var routes = new java.util.ArrayList<AppGateway.Route>();
        for (int i = 0; i < identities.size(); i++) routes.add(new AppGateway.Route(identities.get(i), i, 18001, 18002));
        families.bindings(routes);
    }
    @Override public void installCore(Consumer<String> progress) { throw unavailable("Core installation; supply a matching Darwin Xray binary"); }
    @Override public void installPerApp(Consumer<String> progress) { throw unavailable("Driver installation"); }
    @Override public UpdateDescriptor checkForUpdate(String feed) throws Exception {
        if (!desktopShieldEnabled) throw unavailable("Automatic updates");
        var update = new app.perroute.service.SecureUpdateService().check(feed);
        return new UpdateDescriptor(update.version(), update.url(), update.sha256(), update.size(), update.newer());
    }
    @Override public Path downloadUpdate(UpdateDescriptor update, Consumer<Integer> progress) { throw unavailable("Automatic updates"); }
    @Override public void launchUpdate(Path installer) { throw unavailable("Automatic updates"); }
    @Override public Map<String, String> networkState() {
        if (!desktopShieldEnabled) return Map.of();
        Map<String, String> state = new java.util.LinkedHashMap<>();
        boolean proxyActive = false;
        try {
            var inventory = new app.perroute.platform.macos.proxy.MacNetworkServiceInspector().inspect();
            for (var svc : inventory.services()) {
                var settings = svc.configured().settings().orElse(null);
                if (settings == null) continue;
                Map<String, Object> values = settings.values();
                String httpHost = String.valueOf(values.getOrDefault("HTTPProxy", ""));
                int httpPort = values.get("HTTPPort") instanceof Number n ? n.intValue() : 0;
                boolean httpOn = values.get("HTTPEnable") instanceof Number n ? n.intValue() != 0 : Boolean.TRUE.equals(values.get("HTTPEnable"));
                if (httpOn && "127.0.0.1".equals(httpHost) && httpPort == app.perroute.service.AppProxyLauncher.HTTP_PORT) {
                    proxyActive = true;
                    break;
                }
            }
        } catch (Exception ignored) { }
        state.put(app.perroute.netstate.NetworkStateKeys.PROXY_ENABLE, proxyActive ? "1" : "0");
        state.put(app.perroute.netstate.NetworkStateKeys.PROXY_SERVER,
                proxyActive ? app.perroute.service.WindowsSystemProxyManager.perRouteProxyServer() : "");
        boolean backup = Files.isRegularFile(data.resolve("helper-proxy.pending")) || desktopShield.hasPendingRestore();
        state.put(app.perroute.netstate.NetworkStateKeys.PROXY_BACKUP, backup ? "yes" : "no");
        state.put(app.perroute.netstate.NetworkStateKeys.CORE_PROCESSES, process.isRunning() ? "1" : "0");
        state.put(app.perroute.netstate.NetworkStateKeys.SESSION, Files.isRegularFile(data.resolve("session.active")) ? "yes" : "no");
        state.put(app.perroute.netstate.NetworkStateKeys.DNS, String.join(", ", diagnostics.systemDnsServers()));
        state.put(app.perroute.netstate.NetworkStateKeys.GATEWAY,
                String.join(", ", app.perroute.localnet.LocalNetworkScanner.macDefaultGateways()));
        try {
            List<String> adapters = java.net.NetworkInterface.networkInterfaces()
                    .filter(iface -> { try { return iface.isUp() && !iface.isLoopback(); } catch (Exception e) { return false; } })
                    .map(java.net.NetworkInterface::getName).toList();
            state.put(app.perroute.netstate.NetworkStateKeys.ADAPTERS, String.join(", ", adapters));
        } catch (Exception ignored) { }
        return state;
    }
    @Override public void recover() throws Exception {
        if (!desktopShieldEnabled) throw unavailable("Network recovery");
        if (systemProxy != null) systemProxy.restore();
        if (desktopShield.hasPendingRestore()) desktopShield.restore();
        if (perApp != null) perApp.restore();
        if (process.isRunning()) process.stop();
        Files.deleteIfExists(data.resolve("session.active"));
    }
    @Override public void runGuard(Long parentPid) { throw unavailable("Network guard"); }
    private static UnsupportedOperationException unavailable(String feature) {
        return new UnsupportedOperationException(feature + " is unavailable on this macOS backend");
    }
}
