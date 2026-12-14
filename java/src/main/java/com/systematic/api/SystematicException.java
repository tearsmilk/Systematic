// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.api;

/** The single checked-free error type for the control core; messages are in Russian for the console. */
public class SystematicException extends RuntimeException {
    public SystematicException(String message) {
        super(message);
    }

    public SystematicException(String message, Throwable cause) {
        super(message, cause);
    }
}
