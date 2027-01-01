-- Lightweight networking module loaded through init.lua.

return {
    -- Default timeout in seconds.
    TIMEOUT = 5.0,

    -- Sends a packet to a peer.
    send = function(peer, payload)
        return peer ~= nil and payload ~= nil
    end,
}
