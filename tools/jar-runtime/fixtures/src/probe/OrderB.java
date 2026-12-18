package probe;

import org.bukkit.block.Block;
import org.bukkit.event.EventHandler;
import org.bukkit.event.EventPriority;
import org.bukkit.event.Listener;
import org.bukkit.event.block.BlockBreakEvent;
import org.bukkit.event.player.AsyncPlayerChatEvent;
import org.bukkit.event.player.PlayerJoinEvent;
import org.bukkit.event.player.PlayerQuitEvent;
import org.bukkit.plugin.java.JavaPlugin;

// Если отмена передана через границу плагинов, LOW молчит, а HIGH её видит.
public final class OrderB extends JavaPlugin implements Listener {
    @Override public void onEnable() {
        getServer().getPluginManager().registerEvents(this, this);
    }

    private static boolean marked(String message) {
        return message.equals("marked-pass") || message.equals("marked-stop");
    }

    private static boolean selected(Block block) {
        return block.getY() == 100 && block.getZ() == 2 && (block.getX() == 1 || block.getX() == -1);
    }

    @EventHandler
    public void tied(AsyncPlayerChatEvent event) {
        if (event.getMessage().equals("order-tie")) getLogger().info("order tie B");
    }

    @EventHandler(priority = EventPriority.HIGH, ignoreCancelled = false)
    public void reviewChat(AsyncPlayerChatEvent event) {
        if (event.getMessage().equals("committed-fault")) {
            getLogger().info("order fault chat B observed " + event.isCancelled());
            return;
        }
        if (!marked(event.getMessage())) return;
        getLogger().info("order chat B high " + event.isCancelled());
        if (event.getMessage().equals("marked-pass")) event.setCancelled(false);
    }

    @EventHandler(priority = EventPriority.HIGH)
    public void reviewBlock(BlockBreakEvent event) {
        Block block = event.getBlock();
        if (block.getX() == 3 && block.getY() == 100 && block.getZ() == 2) {
            getLogger().info("order fault block B observed " + event.isCancelled());
            return;
        }
        if (!selected(event.getBlock())) return;
        getLogger().info("order block B high " + event.isCancelled());
        if (event.getBlock().getX() == 1) event.setCancelled(false);
    }

    @EventHandler(priority = EventPriority.LOW, ignoreCancelled = true)
    public void earlyChat(AsyncPlayerChatEvent event) {
        if (marked(event.getMessage())) getLogger().info("order chat B low " + event.isCancelled());
    }

    @EventHandler(ignoreCancelled = true, priority = EventPriority.LOW)
    public void earlyBlock(BlockBreakEvent event) {
        if (selected(event.getBlock())) getLogger().info("order block B low " + event.isCancelled());
    }

    @EventHandler(priority = EventPriority.MONITOR)
    public void finalJoin(PlayerJoinEvent event) {
        getLogger().info("order join B monitor " + event.getPlayer().getName());
    }

    @EventHandler(priority = EventPriority.LOW)
    public void earlyJoin(PlayerJoinEvent event) {
        getLogger().info("order join B low " + event.getPlayer().getName());
    }

    @EventHandler(priority = EventPriority.HIGH)
    public void quit(PlayerQuitEvent event) {
        getLogger().info("order quit B high " + event.getPlayer().getName());
    }
}
