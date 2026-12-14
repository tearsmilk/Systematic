// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.api;

/**
 * A logical port in the virtual network — NOT an OS port. Used to address a microserver through the
 * gateway ({@code /vp <port>}) independently of whatever loopback TCP port its backend really binds.
 */
public record VirtualPort(int value) {
    public VirtualPort {
        if (value < 0 || value > 65535) {
            throw new SystematicException("виртуальный порт вне диапазона 0..65535: " + value);
        }
    }

    @Override
    public String toString() {
        return Integer.toString(value);
    }
}
