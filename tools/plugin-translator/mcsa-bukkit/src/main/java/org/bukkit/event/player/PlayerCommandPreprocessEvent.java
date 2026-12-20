package org.bukkit.event.player;

import org.bukkit.entity.Player;
import org.bukkit.event.Cancellable;

// https://jd.papermc.io/paper/1.21.11/org/bukkit/event/player/PlayerCommandPreprocessEvent.html
public class PlayerCommandPreprocessEvent extends PlayerEvent implements Cancellable {
    private String message;
    private boolean cancelled;
    private final boolean editable;

    public PlayerCommandPreprocessEvent(Player player, String message) {
        this(player, message, true);
    }

    /** Старая граница WASM умеет возвращать только отмену. */
    public PlayerCommandPreprocessEvent(Player player, String message, boolean editable) {
        super(player);
        this.message = message;
        this.editable = editable;
    }

    public String getMessage() { return message; }

    public void setMessage(String message) {
        if (!editable) throw new UnsupportedOperationException("Замена команды требует режима JVM");
        if (message == null || !message.startsWith("/") || message.length() < 2) {
            throw new IllegalArgumentException("Для команды нужен начальный /");
        }
        this.message = message;
    }

    public boolean isCancelled() { return cancelled; }
    public void setCancelled(boolean value) { cancelled = value; }
}
