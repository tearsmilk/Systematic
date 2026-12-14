// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.api;

import java.util.Objects;

/**
 * A validated microserver identifier: 1..=64 chars of {@code [A-Za-z0-9_-]}.
 *
 * <p>Validation lives here (self-written) rather than in any framework; an id that reaches the rest
 * of the system is always already well-formed, so file paths like {@code servers/<id>} are safe.
 */
public final class ServerId implements Comparable<ServerId> {
    private final String value;

    private ServerId(String value) {
        this.value = value;
    }

    /** Parses and validates an id, throwing {@link SystematicException} when it is malformed. */
    public static ServerId of(String raw) {
        Objects.requireNonNull(raw, "id");
        if (raw.isEmpty() || raw.length() > 64) {
            throw new SystematicException("идентификатор сервера должен быть длиной 1..64 символа: '" + raw + "'");
        }
        for (int i = 0; i < raw.length(); i++) {
            char c = raw.charAt(i);
            boolean ok = (c >= 'A' && c <= 'Z') || (c >= 'a' && c <= 'z')
                    || (c >= '0' && c <= '9') || c == '_' || c == '-';
            if (!ok) {
                throw new SystematicException(
                        "недопустимый символ '" + c + "' в идентификаторе сервера '" + raw + "'");
            }
        }
        return new ServerId(raw);
    }

    public String value() {
        return value;
    }

    @Override
    public String toString() {
        return value;
    }

    @Override
    public boolean equals(Object o) {
        return (o instanceof ServerId other) && value.equals(other.value);
    }

    @Override
    public int hashCode() {
        return value.hashCode();
    }

    @Override
    public int compareTo(ServerId o) {
        return value.compareTo(o.value);
    }
}
