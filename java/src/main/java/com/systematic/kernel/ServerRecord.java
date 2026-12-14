// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
package com.systematic.kernel;

import com.systematic.api.ServerId;
import com.systematic.api.ServerState;
import com.systematic.api.VirtualPort;

/** A live view of one microserver the kernel knows about. */
public final class ServerRecord {
    public final ServerId id;
    public final String core;
    public final VirtualPort virtualPort;
    public final boolean autoStart;
    public final String mcVersion; // nullable
    ServerState state;

    ServerRecord(ServerId id, String core, VirtualPort virtualPort, boolean autoStart, String mcVersion,
                 ServerState state) {
        this.id = id;
        this.core = core;
        this.virtualPort = virtualPort;
        this.autoStart = autoStart;
        this.mcVersion = mcVersion;
        this.state = state;
    }

    public ServerId id() {
        return id;
    }

    public String core() {
        return core;
    }

    public VirtualPort virtualPort() {
        return virtualPort;
    }

    public boolean autoStart() {
        return autoStart;
    }

    public String mcVersion() {
        return mcVersion;
    }

    public ServerState state() {
        return state;
    }
}
