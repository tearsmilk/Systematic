// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.config;

import com.systematic.api.SystematicException;

/** Self-written parsing/formatting of human byte sizes ({@code 512M}, {@code 2G}, {@code 1024}). */
public final class Sizes {
    private Sizes() {
    }

    /**
     * Parses a size like {@code "2G"}, {@code "512M"}, {@code "1024K"}, {@code "2048"} into bytes.
     * Suffixes are binary (K=1024, M=1024², G=1024³, T=1024⁴), case-insensitive, optional trailing 'B'.
     */
    public static long parseSize(String raw) {
        if (raw == null) {
            throw new SystematicException("пустой размер");
        }
        String s = raw.trim().toUpperCase();
        if (s.isEmpty()) {
            throw new SystematicException("пустой размер");
        }
        if (s.endsWith("B") && s.length() > 1 && !Character.isDigit(s.charAt(s.length() - 2))) {
            s = s.substring(0, s.length() - 1); // allow "2GB" -> "2G"
        }
        long mult = 1;
        char last = s.charAt(s.length() - 1);
        switch (last) {
            case 'K' -> mult = 1024L;
            case 'M' -> mult = 1024L * 1024L;
            case 'G' -> mult = 1024L * 1024L * 1024L;
            case 'T' -> mult = 1024L * 1024L * 1024L * 1024L;
            default -> {
                if (!Character.isDigit(last)) {
                    throw new SystematicException("неизвестный суффикс размера: '" + raw + "'");
                }
            }
        }
        String digits = (mult == 1) ? s : s.substring(0, s.length() - 1);
        try {
            long n = Long.parseLong(digits.trim());
            if (n < 0) {
                throw new SystematicException("отрицательный размер: '" + raw + "'");
            }
            return n * mult;
        } catch (NumberFormatException e) {
            throw new SystematicException("не число в размере: '" + raw + "'");
        }
    }

    /** Formats bytes back to a compact JVM-flag-friendly string ({@code 2G}, {@code 512M}, {@code 100K}). */
    public static String formatSize(long bytes) {
        long k = 1024L;
        if (bytes != 0 && bytes % (k * k * k) == 0) {
            return (bytes / (k * k * k)) + "G";
        }
        if (bytes != 0 && bytes % (k * k) == 0) {
            return (bytes / (k * k)) + "M";
        }
        if (bytes != 0 && bytes % k == 0) {
            return (bytes / k) + "K";
        }
        return Long.toString(bytes);
    }

    /** Humanized size for display ({@code 1.50 GiB}). */
    public static String human(long bytes) {
        double v = bytes;
        String[] units = {"B", "KiB", "MiB", "GiB", "TiB"};
        int i = 0;
        while (v >= 1024.0 && i < units.length - 1) {
            v /= 1024.0;
            i++;
        }
        if (i == 0) {
            return bytes + " B";
        }
        return String.format(java.util.Locale.ROOT, "%.2f %s", v, units[i]);
    }
}
