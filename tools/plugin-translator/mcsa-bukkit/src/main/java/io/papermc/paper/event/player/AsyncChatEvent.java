package io.papermc.paper.event.player;
import net.kyori.adventure.text.Component;
import org.bukkit.entity.Player;

public final class AsyncChatEvent extends AbstractChatEvent {
    public AsyncChatEvent(Player player, Component message) { this(player, message, message); }
    public AsyncChatEvent(Player player, Component message, Component original) {
        super(player, true, message, original);
    }
}
