package org.bukkit.event.player;

import java.util.Objects;
import java.util.Set;
import org.bukkit.Bukkit;
import org.bukkit.entity.Player;
import org.bukkit.event.Cancellable;
import ru.mcsa.bukkit.ChatRecipients;

// https://jd.papermc.io/paper/1.21.11/org/bukkit/event/player/AsyncPlayerChatEvent.html
public class AsyncPlayerChatEvent extends PlayerEvent implements Cancellable {
    private String message;
    private boolean cancelled;
    private final Set<Player> recipients;

    public AsyncPlayerChatEvent(Player player, String message) {
        this(true, player, message, new ChatRecipients<>(Bukkit.getOnlinePlayers()));
    }

    public AsyncPlayerChatEvent(boolean async, Player player, String message, Set<Player> players) {
        super(player, async);
        this.message = Objects.requireNonNull(message);
        this.recipients = Objects.requireNonNull(players);
    }

    public Set<Player> getRecipients() { return recipients; }
    public String getMessage() { return message; }
    public void setMessage(String value) { message = Objects.requireNonNull(value); }
    @Override public boolean isCancelled() { return cancelled; }
    @Override public void setCancelled(boolean value) { cancelled = value; }
}
