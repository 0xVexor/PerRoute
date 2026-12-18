package app.perroute.compose.controller

import app.perroute.model.AppState
import app.perroute.model.ProxyNode
import app.perroute.parser.ParseResult
import app.perroute.routing.AutoSelection
import app.perroute.runtime.QualityService
import app.perroute.service.QrImportService
import app.perroute.service.RealTunnelProbe
import app.perroute.service.ServerLatencyProbe
import app.perroute.service.SubscriptionService
import java.nio.file.Path
import java.util.concurrent.Callable
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit

/**
 * Owns server measurements (reachability, real-tunnel latency, throughput), node import previews,
 * merging, and de-duplication behind a narrow context rather than mutating the controller directly.
 */
class ServerCatalog(
    private val state: AppState,
    private val latencyProbe: () -> ServerLatencyProbe,
    private val realTunnelProbe: () -> RealTunnelProbe,
    private val subscriptionService: () -> SubscriptionService,
    private val qrImport: () -> QrImportService,
    private val quality: () -> QualityService,
    private val context: Context
) {
    interface Context {
        fun save()
        fun log(text: String)
        fun message(error: Throwable): String
        fun editLock(target: String): ActionResult?
        fun sourceLabel(source: String): String
        fun subscriptions(): List<String>
        fun serversOf(url: String): List<ProxyNode>
        fun storeSubscription(result: ParseResult, url: String)
        fun recordSubscription(url: String, fetched: SubscriptionService.Fetched, previous: List<ProxyNode>)
        fun recordSubscriptionFailure(url: String, error: String)
    }

    @Volatile private var latencyCache = emptyMap<String, Long>()
    @Volatile private var speedCache = emptyMap<String, Long>()

    fun cachedLatencies(): Map<String, Long> = latencyCache

    fun cachedSpeeds(): Map<String, Long> = speedCache

    fun clearCaches() {
        latencyCache = emptyMap()
        speedCache = emptyMap()
    }

    fun retainLive(liveKeys: Set<String>) {
        latencyCache = latencyCache.filterKeys { it in liveKeys }
        speedCache = speedCache.filterKeys { it in liveKeys }
    }

    private fun rememberLatencies(measured: Map<String, Long>) {
        val live = synchronized(state) { state.nodes().mapTo(hashSetOf()) { it.key() } }
        latencyCache = (latencyCache + measured).filterKeys { it in live }
        speedCache = speedCache.filterKeys { it in live }
    }

    fun pingServers(targets: List<ProxyNode>): Map<String, Long> =
        measureEndpoints(targets).also { measured ->
            rememberLatencies(measured)
            measured.forEach { (key, value) -> quality().recordReachability(key, value) }
        }

    private fun measureEndpoints(targets: List<ProxyNode>): Map<String, Long> {
        if (targets.isEmpty()) return emptyMap()
        val executor = Executors.newVirtualThreadPerTaskExecutor()
        return try {
            val probe = latencyProbe()
            val tasks = targets.map { node ->
                Callable {
                    val result = probe.probe(node)
                    node.key() to if (result.reachable()) result.milliseconds() else -1L
                }
            }
            val futures = executor.invokeAll(tasks, 3, TimeUnit.SECONDS)
            targets.indices.associate { index ->
                val value = runCatching {
                    if (futures[index].isCancelled) -1L else futures[index].get().second
                }.getOrDefault(-1L)
                targets[index].key() to value
            }
        } finally {
            executor.shutdownNow()
        }
    }

    fun realTestServers(targets: List<ProxyNode>): Map<String, Long> {
        if (targets.isEmpty()) return emptyMap()
        val executor = Executors.newFixedThreadPool(minOf(3, targets.size), Thread.ofVirtual().factory())
        return try {
            val probe = realTunnelProbe()
            val futures = targets.associateWith { node ->
                executor.submit<Long> {
                    val result = probe.probe(node)
                    if (result.reachable()) result.milliseconds() else -1L
                }
            }
            futures.mapValues { (_, future) -> runCatching { future.get(35, TimeUnit.SECONDS) }.getOrDefault(-1L) }
                .mapKeys { it.key.key() }
                .also { measured ->
                    rememberLatencies(measured)
                    measured.forEach { (key, value) ->
                        quality().recordTunnel(key, value >= 0, value, if (value >= 0) "" else "Real tunnel test failed")
                    }
                }
        } finally {
            executor.shutdownNow()
        }
    }

    fun speedTestServer(node: ProxyNode): Long {
        val result = realTunnelProbe().speed(node)
        if (!result.success()) context.log("Speed test failed for ${PerRouteController.cleanName(node.name())}: ${result.detail()}")
        val speed = if (result.success()) result.bytesPerSecond() else -1L
        speedCache = speedCache + (node.key() to speed)
        return speed
    }

    fun fastestNode(excludeKey: String? = null): Pair<ProxyNode, Long>? {
        val candidates = synchronized(state) { state.nodes().filter { excludeKey == null || it.key() != excludeKey } }
        if (candidates.isEmpty()) return null
        val tcp = pingServers(candidates)
        val finalists = candidates.filter { (tcp[it.key()] ?: -1L) >= 0L }
            .sortedBy { tcp[it.key()] ?: Long.MAX_VALUE }
            .take(8)
        val latencies = realTestServers(finalists)
        return finalists.mapNotNull { node ->
            latencies[node.key()]?.takeIf { it >= 0L }?.let { node to it }
        }.minByOrNull { it.second }
    }

    fun pasteLinks(content: String): ActionResult {
        if (content.isBlank()) return ActionResult(false, "Paste one or more share links.")
        return try {
            val result = subscriptionService().parsePasted(content)
            merge(result, PerRouteController.MANUAL_SOURCE, replaceSource = false)
            context.save()
            parseMessage(result)
        } catch (e: Throwable) {
            ActionResult(false, context.message(e))
        }
    }

    private fun preview(
        result: ParseResult,
        source: String,
        replaceSource: Boolean,
        fetched: SubscriptionService.Fetched? = null
    ): ImportOutcome {
        if (result.nodes().isEmpty()) {
            return ImportOutcome(error = listOfNotNull("No valid servers were found.", result.warnings().firstOrNull()).joinToString(" "))
        }
        return synchronized(state) {
            val replaced = if (replaceSource) state.nodeSources().filterValues { it.equals(source, ignoreCase = true) }.keys else emptySet()
            val kept = state.nodes().filter { it.key() !in replaced }.mapTo(hashSetOf()) { it.identity() }
            val previous = state.nodes().filter { it.key() in replaced }.mapTo(hashSetOf()) { it.identity() }
            val seen = hashSetOf<String>()
            val candidates = result.nodes().filter { seen.add(it.identity()) }
                .map { ImportCandidate(it, it.identity() in kept || it.identity() in previous) }
            val incoming = candidates.mapTo(hashSetOf()) { it.node.identity() }
            ImportOutcome(ImportPreview(source, replaceSource, result, candidates, previous.count { it !in incoming }, fetched))
        }
    }

    fun previewSubscription(url: String): ImportOutcome {
        if (url.isBlank()) return ImportOutcome(error = "Enter a subscription URL.")
        return try {
            val fetched = subscriptionService().fetchDetailed(url.trim())
            preview(fetched.result(), url.trim(), replaceSource = true, fetched)
        } catch (error: Throwable) {
            if (context.subscriptions().any { it.equals(url.trim(), ignoreCase = true) }) {
                context.recordSubscriptionFailure(url.trim(), context.message(error))
            }
            ImportOutcome(error = context.message(error))
        }
    }

    fun previewPasted(content: String): ImportOutcome {
        if (content.isBlank()) return ImportOutcome(error = "Paste one or more share links.")
        return try {
            preview(subscriptionService().parsePasted(content), PerRouteController.MANUAL_SOURCE, replaceSource = false)
        } catch (error: Throwable) {
            ImportOutcome(error = context.message(error))
        }
    }

    fun previewQrImage(path: Path): ImportOutcome = try { previewPasted(qrImport().decode(path)) }
    catch (error: Throwable) { ImportOutcome(error = context.message(error)) }

    fun previewQrClipboard(): ImportOutcome = try { previewPasted(qrImport().decodeClipboard()) }
    catch (error: Throwable) { ImportOutcome(error = context.message(error)) }

    fun previewQrCamera(): ImportOutcome = try { previewPasted(qrImport().decodeCamera()) }
    catch (error: Throwable) { ImportOutcome(error = context.message(error)) }

    fun commitImport(preview: ImportPreview): ActionResult {
        if (preview.replaceSource) context.editLock("subscriptions")?.let { return it }
        return try {
            if (preview.replaceSource) {
                val previous = context.serversOf(preview.source)
                context.storeSubscription(preview.result, preview.source)
                preview.fetched?.let { context.recordSubscription(preview.source, it, previous) }
            } else {
                merge(preview.result, preview.source, replaceSource = false)
                context.save()
            }
            parseMessage(preview.result)
        } catch (error: Throwable) {
            ActionResult(false, context.message(error))
        }
    }

    fun importQrImage(path: Path): ActionResult = try { pasteLinks(qrImport().decode(path)) }
    catch (error: Throwable) { ActionResult(false, context.message(error)) }

    fun importQrClipboard(): ActionResult = try { pasteLinks(qrImport().decodeClipboard()) }
    catch (error: Throwable) { ActionResult(false, context.message(error)) }

    fun importQrCamera(): ActionResult = try { pasteLinks(qrImport().decodeCamera()) }
    catch (error: Throwable) { ActionResult(false, context.message(error)) }

    fun parseMessage(result: ParseResult): ActionResult {
        result.warnings().forEach { context.log("Warning: $it") }
        val count = result.nodes().size
        if (count == 0) return ActionResult(false, listOfNotNull("No valid servers were found.", result.warnings().firstOrNull()).joinToString(" "))
        context.log("$count servers were added or updated.")
        return ActionResult(true, "$count servers are ready.")
    }

    fun merge(result: ParseResult, source: String, replaceSource: Boolean) {
        synchronized(state) {
            var incoming = result.nodes()
            var staleKeys = emptySet<String>()
            if (replaceSource) {
                staleKeys = state.nodeSources().filterValues { it.equals(source, ignoreCase = true) }.keys.toSet()
                val previousKeys = state.nodes().filter { it.key() in staleKeys }.associate { it.identity() to it.key() }
                incoming = incoming.map { node ->
                    val previous = previousKeys[node.identity()]
                    if (previous == null || previous == node.key()) node
                    else ProxyNode(
                        previous, node.name(), node.protocol(), node.address(), node.port(),
                        node.credential(), node.options(), node.sourceLink()
                    )
                }
                state.nodes().removeIf { it.key() in staleKeys }
                staleKeys.forEach { state.nodeSources().remove(it) }
            }
            val merged = linkedMapOf<String, ProxyNode>()
            state.nodes().forEach { merged.putIfAbsent(it.identity(), it) }
            incoming.forEach { node ->
                if (!merged.containsKey(node.identity())) {
                    merged[node.identity()] = node
                    state.nodeSources()[node.key()] = source
                }
            }
            state.nodes().clear()
            state.nodes().addAll(merged.values)
            val liveKeys = state.nodes().mapTo(hashSetOf()) { it.key() }
            state.nodeSources().keys.removeIf { it !in liveKeys }
            staleKeys.filter { it !in liveKeys }.forEach { key ->
                state.favoriteNodeKeys().remove(key)
                state.hiddenNodeKeys().remove(key)
                state.nodeTags().remove(key)
            }
            if (state.selectedNodeKey().isBlank() || state.nodes().none { it.key() == state.selectedNodeKey() }) {
                state.setSelectedNodeKey(state.nodes().firstOrNull()?.key() ?: "")
            }
            val dropped = state.appRoutes().values.filter { it in staleKeys && it !in liveKeys }.distinct()
            if (dropped.isNotEmpty()) {
                context.log(
                    "${dropped.size} assigned ${if (dropped.size == 1) "server is" else "servers are"} no longer in ${context.sourceLabel(source)}. " +
                        "The affected apps keep their assignment until you choose a replacement in Apps."
                )
            }
        }
    }

    fun deduplicateNodes(): Boolean = synchronized(state) {
        val unique = linkedMapOf<String, ProxyNode>()
        val replacements = mutableMapOf<String, String>()
        state.nodes().forEach { node ->
            val kept = unique.putIfAbsent(node.identity(), node)
            if (kept != null) replacements[node.key()] = kept.key()
        }
        if (replacements.isEmpty()) return@synchronized false
        state.nodes().clear()
        state.nodes().addAll(unique.values)
        replacements.forEach { (removed, kept) ->
            state.nodeSources().remove(removed)
            if (state.favoriteNodeKeys().remove(removed)) state.favoriteNodeKeys().add(kept)
            if (state.hiddenNodeKeys().remove(removed)) state.hiddenNodeKeys().add(kept)
            state.nodeTags().remove(removed)?.let { tag -> state.nodeTags().putIfAbsent(kept, tag) }
            state.appRouteLabels().remove(removed)?.let { label -> state.appRouteLabels().putIfAbsent(kept, label) }
        }
        state.appRoutes().replaceAll { _, key -> replacements[key] ?: key }
        state.autoSelections().replaceAll { _, selection ->
            replacements[selection.nodeKey()]?.let { AutoSelection(it, selection.changedAt()) } ?: selection
        }
        replacements[state.selectedNodeKey()]?.let(state::setSelectedNodeKey)
        true
    }
}
