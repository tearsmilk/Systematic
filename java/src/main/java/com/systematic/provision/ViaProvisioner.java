// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.provision;

import org.yaml.snakeyaml.LoaderOptions;
import org.yaml.snakeyaml.Yaml;
import org.yaml.snakeyaml.constructor.SafeConstructor;

import java.net.ProxySelector;
import java.net.URI;
import java.net.http.HttpClient;
import java.net.http.HttpRequest;
import java.net.http.HttpResponse;
import java.nio.file.Files;
import java.nio.file.Path;
import java.time.Duration;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.stream.Stream;

/**
 * Auto-provisions the Via* plugins into a Bukkit-family backend's {@code plugins/} folder so that backend
 * accepts clients of (almost) any Minecraft version — this is how version-agnostic play actually works:
 * Systematic's limbo only needs the client to reach the menu, while ViaVersion/ViaBackwards/ViaRewind running
 * ON THE BACKEND translate gameplay (exactly the Velocity + backend-Via model).
 *
 * <p>Downloads the latest Paper-compatible build of each plugin from Modrinth if it is not already present.
 * Best-effort: any failure is logged and skipped, never fatal to a server start. Via* are third-party plugins
 * dropped into the backend, not linked into Systematic.
 */
public final class ViaProvisioner {
    private static final System.Logger LOG = System.getLogger("systematic.via");

    /** Modrinth project slug -> the jar filename prefix it installs as. */
    private static final Map<String, String> PLUGINS = Map.of(
            "viaversion", "ViaVersion",
            "viabackwards", "ViaBackwards",
            "viarewind", "ViaRewind");

    private static final HttpClient HTTP = HttpClient.newBuilder()
            .proxy(ProxySelector.getDefault())
            .connectTimeout(Duration.ofSeconds(20))
            .followRedirects(HttpClient.Redirect.NORMAL)
            .build();

    private static final String USER_AGENT = "systematic/0.1 (minecraft control core)";

    private ViaProvisioner() {
    }

    /** Core kinds that take Bukkit-style plugins (and thus Via* as plugins). */
    public static boolean supportsBukkitPlugins(String core) {
        return switch (core == null ? "" : core.trim().toLowerCase(Locale.ROOT)) {
            case "bukkit", "spigot", "paper", "purpur", "leaf", "folia" -> true;
            default -> false;
        };
    }

    /**
     * Ensures ViaVersion/ViaBackwards/ViaRewind are present in {@code pluginsDir}, downloading any that are
     * missing. Best-effort; never throws.
     */
    public static void ensure(Path pluginsDir) {
        try {
            Files.createDirectories(pluginsDir);
        } catch (Exception e) {
            LOG.log(System.Logger.Level.WARNING, "Via: не удалось создать " + pluginsDir + ": " + e.getMessage());
            return;
        }
        for (var entry : PLUGINS.entrySet()) {
            String slug = entry.getKey();
            String prefix = entry.getValue();
            try {
                if (alreadyPresent(pluginsDir, prefix)) {
                    LOG.log(System.Logger.Level.INFO, "Via: " + prefix + " уже установлен — пропускаю");
                    continue;
                }
                String[] file = latestPaperFile(slug); // [filename, url]
                if (file == null) {
                    LOG.log(System.Logger.Level.WARNING, "Via: не нашёл paper-сборку для " + slug);
                    continue;
                }
                Path target = pluginsDir.resolve(file[0]);
                download(file[1], target);
                LOG.log(System.Logger.Level.INFO, "Via: установлен " + file[0]);
            } catch (Exception e) {
                LOG.log(System.Logger.Level.WARNING, "Via: " + slug + " пропущен: " + e.getMessage());
            }
        }
    }

    private static boolean alreadyPresent(Path pluginsDir, String prefix) throws Exception {
        String low = prefix.toLowerCase(Locale.ROOT);
        try (Stream<Path> s = Files.list(pluginsDir)) {
            return s.anyMatch(p -> {
                String n = p.getFileName().toString().toLowerCase(Locale.ROOT);
                return n.startsWith(low) && n.endsWith(".jar");
            });
        }
    }

    /** Queries Modrinth for the newest Paper-compatible version of {@code slug}; returns [filename, url]. */
    @SuppressWarnings("unchecked")
    private static String[] latestPaperFile(String slug) throws Exception {
        URI uri = URI.create("https://api.modrinth.com/v2/project/" + slug
                + "/version?loaders=%5B%22paper%22%5D&limit=1");
        HttpRequest req = HttpRequest.newBuilder(uri)
                .header("User-Agent", USER_AGENT)
                .timeout(Duration.ofSeconds(30))
                .GET()
                .build();
        HttpResponse<String> resp = HTTP.send(req, HttpResponse.BodyHandlers.ofString());
        if (resp.statusCode() != 200) {
            throw new IllegalStateException("Modrinth HTTP " + resp.statusCode());
        }
        return parseLatestFile(resp.body());
    }

    /** Pure: extracts [filename, url] of the primary file of the first version in a Modrinth version-list JSON. */
    @SuppressWarnings("unchecked")
    static String[] parseLatestFile(String json) {
        // JSON is a subset of YAML — parse with SnakeYAML's SafeConstructor (no extra dependency).
        Object root = new Yaml(new SafeConstructor(new LoaderOptions())).load(json);
        if (!(root instanceof List<?> versions) || versions.isEmpty()) {
            return null;
        }
        Map<String, Object> version = (Map<String, Object>) versions.get(0);
        Object filesObj = version.get("files");
        if (!(filesObj instanceof List<?> files) || files.isEmpty()) {
            return null;
        }
        Map<String, Object> chosen = null;
        for (Object o : files) {
            Map<String, Object> f = (Map<String, Object>) o;
            if (Boolean.TRUE.equals(f.get("primary"))) {
                chosen = f;
                break;
            }
        }
        if (chosen == null) {
            chosen = (Map<String, Object>) files.get(0);
        }
        String filename = String.valueOf(chosen.get("filename"));
        String url = String.valueOf(chosen.get("url"));
        return new String[]{filename, url};
    }

    private static void download(String url, Path target) throws Exception {
        HttpRequest req = HttpRequest.newBuilder(URI.create(url))
                .header("User-Agent", USER_AGENT)
                .timeout(Duration.ofMinutes(3))
                .GET()
                .build();
        Path tmp = target.resolveSibling(target.getFileName() + ".part");
        HttpResponse<Path> resp = HTTP.send(req, HttpResponse.BodyHandlers.ofFile(tmp));
        if (resp.statusCode() != 200) {
            Files.deleteIfExists(tmp);
            throw new IllegalStateException("загрузка HTTP " + resp.statusCode() + " для " + url);
        }
        Files.move(tmp, target, java.nio.file.StandardCopyOption.REPLACE_EXISTING);
    }
}
