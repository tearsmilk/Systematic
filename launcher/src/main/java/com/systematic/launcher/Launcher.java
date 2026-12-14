// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.launcher;

import java.io.InputStream;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.StandardCopyOption;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;

/**
 * Тонкий загрузчик для запертых на {@code java -jar} панельных хостингов.
 *
 * <p>Сам Systematic — нативный статический (musl) бинарник, но многие панели умеют запускать ТОЛЬКО
 * {@code java -jar server.jar}. Этот крошечный jar несёт нативный бинарник внутри (ресурс
 * {@code /native/systematic}), при старте распаковывает его в рабочую папку, делает исполняемым и
 * запускает, пробрасывая stdin/stdout/stderr напрямую (inheritIO) — чтобы интерактивная консоль работала,
 * а панель видела лог запуска. Код возврата дочернего процесса пробрасывается наружу.
 *
 * <p>ЧЕСТНОЕ ОГРАНИЧЕНИЕ: это работает, только если хостинг разрешает запускать дочерние процессы
 * ({@code ProcessBuilder}) и исполнять файл из рабочей папки (не смонтирована {@code noexec}). На
 * действительно запертых слотах это стоит проверить разово.
 */
public final class Launcher {
    /** Путь ресурса с вшитым нативным бинарником. Заполняется сборкой (см. launcher/build.sh). */
    private static final String NATIVE_RESOURCE = "/native/systematic";
    /** Папка в рабочем каталоге, куда распаковывается бинарник. */
    private static final String RUNTIME_DIR = ".systematic-runtime";

    private Launcher() {
    }

    public static void main(String[] args) throws Exception {
        Path dir = Path.of(RUNTIME_DIR);
        Files.createDirectories(dir);
        Path bin = dir.resolve("systematic");

        extract(bin);
        if (!bin.toFile().setExecutable(true, false)) {
            System.err.println("[launcher] предупреждение: не удалось выставить флаг исполнения на " + bin);
        }

        List<String> cmd = new ArrayList<>();
        cmd.add(bin.toAbsolutePath().toString());
        cmd.addAll(Arrays.asList(args));

        Process child;
        try {
            child = new ProcessBuilder(cmd).inheritIO().start();
        } catch (Exception e) {
            System.err.println("[launcher] не удалось запустить нативный Systematic: " + e.getMessage());
            System.err.println("[launcher] хостинг может запрещать запуск процессов или exec из рабочей папки "
                    + "(noexec). Запустите на хостинге, где это разрешено.");
            System.exit(1);
            return;
        }

        // Пробрасываем остановку: при завершении JVM корректно гасим дочерний процесс.
        Runtime.getRuntime().addShutdownHook(new Thread(() -> {
            if (child.isAlive()) {
                child.destroy();
                try {
                    if (!child.waitFor(10, java.util.concurrent.TimeUnit.SECONDS)) {
                        child.destroyForcibly();
                    }
                } catch (InterruptedException ignored) {
                    Thread.currentThread().interrupt();
                }
            }
        }, "launcher-shutdown"));

        System.exit(child.waitFor());
    }

    /** Распаковывает вшитый бинарник в {@code bin} (перезаписывая, чтобы не осталось устаревшей копии). */
    private static void extract(Path bin) throws Exception {
        try (InputStream in = Launcher.class.getResourceAsStream(NATIVE_RESOURCE)) {
            if (in == null) {
                System.err.println("[launcher] в jar нет вшитого бинарника (" + NATIVE_RESOURCE
                        + "). Соберите через launcher/build.sh.");
                System.exit(1);
                return;
            }
            Files.copy(in, bin, StandardCopyOption.REPLACE_EXISTING);
        }
    }
}
