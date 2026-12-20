package io.papermc.paper.event.player;
import net.kyori.adventure.text.Component;
import org.bukkit.entity.Player;

public final class ChatEvent extends AbstractChatEvent {
    public ChatEvent(Player player, Component message, Component original) {
        super(player, false, message, original);
    }
}
