// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.console;

import com.systematic.api.SystematicException;
import com.systematic.config.Config;
import com.systematic.config.Sizes;
import com.systematic.ipc.IcpCodec;
import com.systematic.kernel.Kernel;
import com.systematic.kernel.ServerRecord;
import com.systematic.memory.Memory;
import com.systematic.memory.SystemMemory;
import com.systematic.scheduler.Affinity;
import com.systematic.scheduler.Plan;
import com.systematic.scheduler.Utilization;
import com.systematic.vnet.AdapterInfo;

import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;
import java.util.Locale;
import java.util.TreeSet;

/**
 * Systematic's interactive management console. {@link #execute} parses one command line and returns a
 * {@link Response}: the lines to print plus an optional {@link Action} the bootstrap carries out. Query
 * commands read the kernel directly. Parsing and dispatch are pure and synchronous.
 */
public final class Console {
    private Console() {
    }

    private record Doc(String name, String usage, String about) {
    }

    private static final List<Doc> COMMANDS = List.of(
            new Doc("help", "help", "показать список команд"),
            new Doc("status", "status", "состояние ядра и микросерверов"),
            new Doc("stop", "stop", "корректно остановить Systematic"),
            new Doc("reload", "reload", "перечитать config.yml"),
            new Doc("server", "server <list|info <id>|start|stop|restart|console|send>", "управление микросерверами"),
            new Doc("cpu", "cpu <info|usage|affinity|rebalance>", "вычислительные ресурсы"),
            new Doc("memory", "memory <info|usage>", "память"),
            new Doc("vp", "vp <list|info <port>>", "виртуальные порты"),
            new Doc("player", "player <list|transfer <uuid> <vp>>", "игроки"),
            new Doc("network", "network <info|connections>", "сеть"));

    public static Response execute(Kernel kernel, String line) {
        String[] parts = line.trim().isEmpty() ? new String[0] : line.trim().split("\\s+");
        if (parts.length == 0) {
            return Response.lines(List.of());
        }
        String cmd = parts[0];
        String[] args = Arrays.copyOfRange(parts, 1, parts.length);
        return switch (cmd) {
            case "help", "?" -> Response.lines(helpText());
            case "status" -> Response.lines(status(kernel));
            case "stop", "exit", "quit" -> Response.line("Останавливаю Systematic…").with(Action.stop());
            case "reload" -> Response.line("Перечитываю config.yml…").with(Action.reload());
            case "server" -> server(kernel, args);
            case "cpu" -> cpu(kernel, args);
            case "memory" -> memory(kernel, args);
            case "vp" -> vp(kernel, args);
            case "player" -> player(kernel, args);
            case "network" -> network(kernel, args);
            default -> Response.line("Неизвестная команда «" + cmd + "». Наберите help.");
        };
    }

    private static List<String> helpText() {
        List<String> out = new ArrayList<>();
        out.add("Команды Systematic:");
        for (Doc c : COMMANDS) {
            out.add(String.format("  %-40s — %s", c.usage(), c.about()));
        }
        return out;
    }

    private static String vpLabel(ServerRecord r) {
        return "VP" + r.virtualPort().value();
    }

    private static List<String> status(Kernel kernel) {
        long secs = kernel.uptime().toSeconds();
        List<String> out = new ArrayList<>();
        out.add(String.format("Systematic: аптайм %dч %dм %dс, микросерверов: %d",
                secs / 3600, (secs % 3600) / 60, secs % 60, kernel.serverCount()));
        Config.NetworkConfig n = kernel.config().network();
        out.add(String.format("Сеть: %s:%d, online-mode=%s, лимбо-VP по умолчанию %d",
                n.bind(), n.port(), n.onlineMode(), n.defaultVirtualPort()));
        for (ServerRecord r : kernel.servers()) {
            out.add(String.format("  %-16s %-8s %-10s core=%s auto=%s",
                    r.id(), vpLabel(r), kernel.effectiveState(r).label(), r.core(), r.autoStart()));
        }
        return out;
    }

    private static Response server(Kernel kernel, String[] args) {
        String sub = args.length == 0 ? "list" : args[0];
        switch (sub) {
            case "list" -> {
                List<String> out = new ArrayList<>();
                out.add("Микросерверы (" + kernel.serverCount() + "):");
                for (ServerRecord r : kernel.servers()) {
                    out.add(String.format("  %-16s %-8s %-10s core=%s mc=%s auto=%s",
                            r.id(), vpLabel(r), kernel.effectiveState(r).label(), r.core(),
                            r.mcVersion() == null ? "?" : r.mcVersion(), r.autoStart()));
                }
                return Response.lines(out);
            }
            case "info" -> {
                if (args.length < 2) {
                    return Response.line("Использование: server info <id>");
                }
                try {
                    ServerRecord r = kernel.server(args[1]);
                    return Response.lines(List.of(
                            "Сервер " + r.id(),
                            "  состояние:        " + kernel.effectiveState(r).label(),
                            "  ядро:             " + r.core(),
                            "  виртуальный порт: " + vpLabel(r),
                            "  mc-версия:        " + (r.mcVersion() == null ? "не указана" : r.mcVersion()),
                            "  авто-запуск:      " + r.autoStart()));
                } catch (SystematicException e) {
                    return Response.line("Ошибка: " + e.getMessage());
                }
            }
            case "start" -> {
                return withId(args, "server start <id>",
                        id -> Response.line("Запускаю " + id + "…").with(Action.startServer(id)));
            }
            case "stop" -> {
                return withId(args, "server stop <id>",
                        id -> Response.line("Останавливаю " + id + "…").with(Action.stopServer(id)));
            }
            case "restart" -> {
                return withId(args, "server restart <id>",
                        id -> Response.line("Перезапускаю " + id + "…").with(Action.restartServer(id)));
            }
            case "console" -> {
                return withId(args, "server console <id>",
                        id -> Response.line("Последний вывод " + id + ":").with(Action.showConsole(id)));
            }
            case "send" -> {
                if (args.length < 2) {
                    return Response.line("Использование: server send <id> <команда...>");
                }
                String joined = String.join(" ", Arrays.copyOfRange(args, 2, args.length));
                if (joined.isEmpty()) {
                    return Response.line("Использование: server send <id> <команда...>");
                }
                return Response.line("-> " + args[1] + ": " + joined)
                        .with(Action.sendConsole(args[1], joined));
            }
            case "create", "delete" -> {
                return Response.line("server " + sub + ": создание/удаление серверов появится позже.");
            }
            default -> {
                return Response.line("Неизвестная подкоманда «server " + sub + "». Наберите help.");
            }
        }
    }

    private static Response withId(String[] args, String usage, java.util.function.Function<String, Response> f) {
        if (args.length < 2) {
            return Response.line("Использование: " + usage);
        }
        return f.apply(args[1]);
    }

    private static Response cpu(Kernel kernel, String[] args) {
        String sub = args.length == 0 ? "info" : args[0];
        switch (sub) {
            case "info" -> {
                var topo = kernel.topology();
                List<String> out = new ArrayList<>();
                out.add(String.format("Процессоры: %d логических, %d физических, SMT: %s",
                        topo.logical(), topo.physical(), topo.isSmt() ? "да" : "нет"));
                out.add("Зарезервировано под Systematic: " + kernel.reservedCpus());
                out.add("Режим планировщика: " + kernel.config().scheduler().mode());
                out.add("План распределения ядер по серверам:");
                Plan plan = kernel.cpuPlan();
                for (var e : plan.assignments().entrySet()) {
                    out.add(String.format("  %-16s CPU [%s]", e.getKey(), Affinity.cpuList(e.getValue())));
                }
                for (String w : plan.warnings()) {
                    out.add("  ⚠ " + w);
                }
                return Response.lines(out);
            }
            case "usage" -> {
                Utilization u = kernel.sampleCpuUsage();
                if (u == null) {
                    return Response.line("Загрузка CPU недоступна на этой ОС.");
                }
                List<String> out = new ArrayList<>();
                out.add(String.format(Locale.ROOT, "Загрузка CPU: %.0f%% (всего)", u.total() * 100.0));
                for (int i = 0; i < u.perCpu().size(); i++) {
                    out.add(String.format(Locale.ROOT, "  cpu%d: %.0f%%", i, u.perCpu().get(i) * 100.0));
                }
                return Response.lines(out);
            }
            case "affinity" -> {
                if (args.length >= 3) {
                    TreeSet<Integer> cpus = parseCpuList(args[2]);
                    if (cpus.isEmpty()) {
                        return Response.line("Неверный список CPU. Пример: cpu affinity prison 4,5,6-7");
                    }
                    try {
                        kernel.setAffinity(args[1], cpus);
                        return Response.line(args[1] + ": привязан к CPU [" + Affinity.cpuList(cpus) + "]");
                    } catch (SystematicException e) {
                        return Response.line("Ошибка: " + e.getMessage());
                    }
                }
                Plan plan = kernel.cpuPlan();
                List<String> out = new ArrayList<>();
                out.add("Привязка CPU (план):");
                for (var e : plan.assignments().entrySet()) {
                    Long pid = kernel.serverPid(e.getKey());
                    out.add(String.format("  %-16s CPU [%s]  pid=%s", e.getKey(),
                            Affinity.cpuList(e.getValue()), pid == null ? "—" : pid));
                }
                return Response.lines(out);
            }
            case "rebalance" -> {
                return Response.lines(kernel.rebalance());
            }
            default -> {
                return Response.line("Неизвестная подкоманда «cpu " + sub + "».");
            }
        }
    }

    /** Parses a CPU list like "2,3,4-7" into a set. */
    static TreeSet<Integer> parseCpuList(String raw) {
        TreeSet<Integer> set = new TreeSet<>();
        for (String partRaw : raw.split(",")) {
            String part = partRaw.trim();
            if (part.isEmpty()) {
                continue;
            }
            int dash = part.indexOf('-');
            try {
                if (dash > 0) {
                    int a = Integer.parseInt(part.substring(0, dash).trim());
                    int b = Integer.parseInt(part.substring(dash + 1).trim());
                    for (int c = a; c <= b; c++) {
                        set.add(c);
                    }
                } else {
                    set.add(Integer.parseInt(part));
                }
            } catch (NumberFormatException ignored) {
                // skip malformed part
            }
        }
        return set;
    }

    private static Response memory(Kernel kernel, String[] args) {
        String sub = args.length == 0 ? "info" : args[0];
        switch (sub) {
            case "info" -> {
                List<String> out = new ArrayList<>();
                SystemMemory sm = kernel.systemMemory();
                if (sm != null) {
                    out.add("Память системы: всего " + Memory.humanBytes(sm.total())
                            + ", доступно " + Memory.humanBytes(sm.available()));
                } else {
                    out.add("Память системы: недоступно на этой ОС.");
                }
                out.add("Зарезервировано под Systematic: " + Memory.humanBytes(kernel.reservedBytes()));
                out.add("Лимиты серверов (min/max):");
                for (ServerRecord r : kernel.servers()) {
                    Config.ServerConfig sc = kernel.config().servers().get(r.id().value());
                    String min = (sc != null && sc.memory().minBytes() != null)
                            ? Sizes.formatSize(sc.memory().minBytes()) : "—";
                    String max = (sc != null && sc.memory().maxBytes() != null)
                            ? Sizes.formatSize(sc.memory().maxBytes()) : "—";
                    out.add(String.format("  %-16s Xms %s  Xmx %s", r.id(), min, max));
                }
                return Response.lines(out);
            }
            case "usage" -> {
                List<String> out = new ArrayList<>();
                SystemMemory sm = kernel.systemMemory();
                if (sm != null) {
                    out.add("Память системы: доступно " + Memory.humanBytes(sm.available())
                            + " из " + Memory.humanBytes(sm.total()));
                }
                out.add("RSS процессов серверов:");
                boolean any = false;
                for (ServerRecord r : kernel.servers()) {
                    Long rss = kernel.serverRss(r.id().value());
                    if (rss != null) {
                        any = true;
                        Long xmx = kernel.serverXmxBytes(r.id().value());
                        out.add(String.format("  %-16s RSS %s  (Xmx %s)", r.id(),
                                Memory.humanBytes(rss), xmx == null ? "—" : Memory.humanBytes(xmx)));
                    }
                }
                if (!any) {
                    out.add("  (нет запущенных серверов)");
                }
                return Response.lines(out);
            }
            default -> {
                return Response.line("Неизвестная подкоманда «memory " + sub + "».");
            }
        }
    }

    private static Response vp(Kernel kernel, String[] args) {
        String sub = args.length == 0 ? "list" : args[0];
        switch (sub) {
            case "list" -> {
                List<String> out = new ArrayList<>();
                out.add("Виртуальные порты:");
                List<ServerRecord> rows = new ArrayList<>(kernel.servers());
                rows.sort((x, y) -> Integer.compare(x.virtualPort().value(), y.virtualPort().value()));
                for (ServerRecord r : rows) {
                    out.add("  " + vpLabel(r) + " -> " + r.id() + " (" + kernel.effectiveState(r).label() + ")");
                }
                return Response.lines(out);
            }
            case "info" -> {
                Integer port = (args.length >= 2) ? tryParse(args[1]) : null;
                if (port == null) {
                    return Response.line("Использование: vp info <порт>");
                }
                ServerRecord r = kernel.serverByVirtualPort(port);
                if (r == null) {
                    return Response.line("Виртуальный порт " + port + " не зарегистрирован.");
                }
                return Response.line(vpLabel(r) + " -> " + r.id() + " (" + kernel.effectiveState(r).label() + ")");
            }
            default -> {
                return Response.line("Неизвестная подкоманда «vp " + sub + "».");
            }
        }
    }

    private static Response player(Kernel kernel, String[] args) {
        String sub = args.length == 0 ? "list" : args[0];
        switch (sub) {
            case "list" -> {
                List<String[]> players = kernel.players();
                List<String> out = new ArrayList<>();
                out.add("Игроки в лимбо (" + players.size() + "):");
                for (String[] p : players) {
                    out.add("  " + p[0] + "  " + p[1]);
                }
                if (players.isEmpty()) {
                    out.add("  (никого)");
                }
                return Response.lines(out);
            }
            case "transfer" -> {
                if (args.length < 2) {
                    return Response.line("Использование: player transfer <сервер|виртуальный-порт>");
                }
                return Response.line("player transfer " + args[1] + ": " + kernel.resolveTransfer(args[1]));
            }
            default -> {
                return Response.line("Неизвестная подкоманда «player " + sub + "».");
            }
        }
    }

    private static Response network(Kernel kernel, String[] args) {
        String sub = args.length == 0 ? "info" : args[0];
        switch (sub) {
            case "info" -> {
                Config.NetworkConfig n = kernel.config().network();
                String icp = kernel.icpEndpoint();
                return Response.lines(List.of(
                        "Публичный адрес: " + n.bind() + ":" + n.port(),
                        "online-mode: " + n.onlineMode(),
                        "ICP: " + (icp == null ? "не запущен" : icp) + " (протокол v" + IcpCodec.PROTOCOL_VERSION + ")",
                        "Транспорт к бэкендам: " + kernel.config().transport().preferred()
                                + " (fallback TCP: " + kernel.config().transport().allowLocalTcpFallback() + ")"));
            }
            case "connections" -> {
                List<AdapterInfo> adapters = kernel.vnetList();
                List<String> out = new ArrayList<>();
                out.add("Адаптеры (ICP):");
                for (AdapterInfo a : adapters) {
                    String hb = (a.lastHeartbeatAgeMs() == null) ? "—" : (a.lastHeartbeatAgeMs() + " мс назад");
                    out.add(String.format("  %-16s VP%d  %s  сессий=%d  трафик ↓%s ↑%s  heartbeat %s",
                            a.server(), a.virtualPort().value(), a.connected() ? "подключён" : "offline",
                            a.sessions(), Memory.humanBytes(a.bytesIn()), Memory.humanBytes(a.bytesOut()), hb));
                }
                if (adapters.isEmpty()) {
                    out.add("  (нет)");
                }
                return Response.lines(out);
            }
            default -> {
                return Response.line("Неизвестная подкоманда «network " + sub + "».");
            }
        }
    }

    private static Integer tryParse(String s) {
        try {
            int v = Integer.parseInt(s.trim());
            return (v >= 0 && v <= 65535) ? v : null;
        } catch (NumberFormatException e) {
            return null;
        }
    }
}
