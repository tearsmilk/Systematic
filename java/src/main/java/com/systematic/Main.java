// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic;

import com.systematic.config.Config;
import com.systematic.console.Action;
import com.systematic.console.Console;
import com.systematic.console.Response;
import com.systematic.kernel.Kernel;
import com.systematic.kernel.ServerRecord;

import java.io.BufferedReader;
import java.io.IOException;
import java.io.InputStreamReader;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.List;

/**
 * Systematic entry point ({@code java -jar systematic.jar}). Loads (or creates) {@code config.yml}, builds the
 * kernel, starts the ICP control plane and the Minecraft gateway (limbo), auto-starts configured servers, then
 * runs the interactive console until {@code stop}, EOF or Ctrl-C — shutting child processes down cleanly.
 */
public final class Main {
    private Main() {
    }

    public static void main(String[] args) throws Exception {
        // Force UTF-8 on the console so the Russian UI renders regardless of the platform's default charset
        // (a panel container's stdout is often not UTF-8).
        System.setOut(new java.io.PrintStream(
                new java.io.FileOutputStream(java.io.FileDescriptor.out), true, StandardCharsets.UTF_8));
        System.setErr(new java.io.PrintStream(
                new java.io.FileOutputStream(java.io.FileDescriptor.err), true, StandardCharsets.UTF_8));

        Path configPath = configPathFromArgs(args);
        Config config = loadOrCreateConfig(configPath);

        Kernel kernel = new Kernel(config);
        log("Systematic запущен (config: " + configPath + "), микросерверов: " + kernel.serverCount());

        // ICP before children: each child's env carries the ICP endpoint + its token for an adapter to connect back.
        try {
            var ep = kernel.startIcp();
            log("ICP слушает на " + ep);
        } catch (IOException e) {
            warn("не удалось запустить ICP: " + e.getMessage());
        }
        try {
            var addr = kernel.startGateway();
            log("Шлюз Minecraft (лимбо) слушает на " + addr);
        } catch (IOException e) {
            warn("не удалось запустить шлюз Minecraft: " + e.getMessage());
        }

        for (ServerRecord r : kernel.autoStartServers()) {
            try {
                kernel.startServer(r.id().value());
                log("авто-запуск: " + r.id());
            } catch (RuntimeException e) {
                warn("авто-запуск " + r.id() + " пропущен: " + e.getMessage());
            }
        }

        Runtime.getRuntime().addShutdownHook(new Thread(kernel::stopAll, "systematic-shutdown"));
        log("Введите help для списка команд. stop или Ctrl-C — остановка.");

        runConsole(kernel, configPath);

        kernel.stopAll();
        log("Systematic остановлен.");
    }

    private static Path configPathFromArgs(String[] args) {
        for (int i = 0; i < args.length; i++) {
            String a = args[i];
            if ((a.equals("--config") || a.equals("-c")) && i + 1 < args.length) {
                return Path.of(args[i + 1]);
            }
            if (!a.startsWith("-")) {
                return Path.of(a);
            }
        }
        return Path.of("config.yml");
    }

    private static Config loadOrCreateConfig(Path path) throws IOException {
        if (!Files.exists(path)) {
            warn(path + " не найден — создаю конфиг по умолчанию");
            Files.writeString(path, Config.defaultYaml(), StandardCharsets.UTF_8);
        }
        return Config.load(path);
    }

    private static void runConsole(Kernel kernel, Path configPath) throws IOException {
        BufferedReader in = new BufferedReader(new InputStreamReader(System.in, StandardCharsets.UTF_8));
        prompt();
        String line;
        while ((line = in.readLine()) != null) {
            String trimmed = line.trim();
            if (trimmed.isEmpty()) {
                prompt();
                continue;
            }
            Response response = Console.execute(kernel, trimmed);
            for (String out : response.lines()) {
                System.out.println(out);
            }
            boolean stop = handleAction(kernel, configPath, response.action());
            if (stop) {
                break;
            }
            prompt();
        }
    }

    /** Carries out a command's follow-up action; returns true to stop the console loop. */
    private static boolean handleAction(Kernel kernel, Path configPath, Action action) {
        switch (action.kind()) {
            case STOP -> {
                return true;
            }
            case RELOAD -> reload(kernel, configPath);
            case START_SERVER -> tryKernel(() -> kernel.startServer(action.a()));
            case STOP_SERVER -> tryKernel(() -> kernel.stopServer(action.a()));
            case RESTART_SERVER -> tryKernel(() -> kernel.restartServer(action.a()));
            case SEND_CONSOLE -> tryKernel(() -> kernel.sendConsole(action.a(), action.b()));
            case SHOW_CONSOLE -> {
                List<String> logs = kernel.recentLogs(action.a());
                if (logs.isEmpty()) {
                    System.out.println("(вывода пока нет)");
                } else {
                    logs.forEach(System.out::println);
                }
            }
            case NONE -> {
                // nothing to do
            }
        }
        return false;
    }

    private static void reload(Kernel kernel, Path configPath) {
        try {
            int n = kernel.reload(Config.load(configPath));
            log("Конфиг перечитан: " + n + " микросерверов.");
        } catch (RuntimeException e) {
            System.out.println("Ошибка reload: " + e.getMessage());
        }
    }

    private static void tryKernel(Runnable r) {
        try {
            r.run();
        } catch (RuntimeException e) {
            System.out.println("Ошибка: " + e.getMessage());
        }
    }

    private static void prompt() {
        System.out.print("systematic> ");
        System.out.flush();
    }

    private static void log(String msg) {
        System.out.println("[INFO] " + msg);
    }

    private static void warn(String msg) {
        System.out.println("[WARN] " + msg);
    }
}
