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

// Порядок объявления намеренно не совпадает с порядком вызова.
public final class OrderA extends JavaPlugin implements Listener {
    @Override public void onEnable() {
        getServer().getPluginManager().registerEvents(this, this);
        getServer().getPluginManager().registerEvents(new Skipped(), this);
        getServer().getPluginManager().registerEvents(new Fault(this), this);
    }

    @EventHandler
    public void tied(AsyncPlayerChatEvent event) {
        if (event.getMessage().equals("order-tie")) getLogger().info("order tie A");
    }

    @EventHandler(priority = EventPriority.LOWEST)
    public void commitChat(AsyncPlayerChatEvent event) {
        if (event.getMessage().equals("order-budget")) {
            event.setMessage("committed-budget");
            event.setCancelled(true);
            getLogger().info("order budget saved");
        } else if (event.getMessage().equals("order-fault")) {
            event.setMessage("committed-fault");
            event.setCancelled(true);
            getLogger().info("order fault chat A committed");
            event.getPlayer().sendMessage("order fault chat saved");
        }
    }

    @EventHandler(priority = EventPriority.LOWEST)
    public void commitBlock(BlockBreakEvent event) {
        Block block = event.getBlock();
        if (block.getX() != 3 || block.getY() != 100 || block.getZ() != 2) return;
        event.setCancelled(true);
        getLogger().info("order fault block A committed");
        event.getPlayer().sendMessage("order fault block saved");
    }

    // Отдельные регистрации задают порядок внутри одного приоритета.
    static final class Skipped implements Listener {
        @EventHandler(priority = EventPriority.LOWEST, ignoreCancelled = true)
        public void skipped(AsyncPlayerChatEvent event) {
            if (event.getMessage().equals("committed-fault")) {
                event.getPlayer().sendMessage("order fault leaked skipped");
            }
        }
    }

    static final class Fault implements Listener {
        private final OrderA owner;
        Fault(OrderA owner) { this.owner = owner; }

        @EventHandler(priority = EventPriority.LOWEST)
        public void faultChat(AsyncPlayerChatEvent event) {
            if (!event.isCancelled()) return;
            if (event.getMessage().equals("committed-budget")) {
                event.setMessage("discard-budget");
                event.setCancelled(false);
                // По отдельности оба вызова уложились бы в лимит сообщений.
                for (int i = 0; i < 64; i++) owner.getLogger().info("order budget leaked");
            } else if (event.getMessage().equals("committed-fault")) {
                event.setMessage("discard-fault");
                event.setCancelled(false);
                owner.getLogger().info("order fault leaked chat");
                event.getPlayer().sendMessage("order fault leaked chat");
                int n = event.getMessage().length();
                event.setCancelled(1 / (n - n) == 0);
            }
        }

        @EventHandler(priority = EventPriority.LOWEST)
        public void faultBlock(BlockBreakEvent event) {
            Block block = event.getBlock();
            if (block.getX() != 3 || block.getY() != 100 || block.getZ() != 2) return;
            event.setCancelled(false);
            owner.getLogger().info("order fault leaked block");
            event.getPlayer().sendMessage("order fault leaked block");
            event.setCancelled(1 / (block.getX() - 3) == 0);
        }
    }

    private static boolean marked(String message) {
        return message.equals("marked-pass") || message.equals("marked-stop");
    }

    private static boolean selected(Block block) {
        return block.getY() == 100 && block.getZ() == 2 && (block.getX() == 1 || block.getX() == -1);
    }

    @EventHandler(priority = EventPriority.MONITOR)
    public void finalChat(AsyncPlayerChatEvent event) {
        if (marked(event.getMessage())) getLogger().info("order chat A monitor " + event.isCancelled());
    }

    @EventHandler(priority = EventPriority.MONITOR)
    public void finalBlock(BlockBreakEvent event) {
        if (selected(event.getBlock())) getLogger().info("order block A monitor " + event.isCancelled());
    }

    @EventHandler(ignoreCancelled = true, priority = EventPriority.HIGHEST)
    public void permittedChat(AsyncPlayerChatEvent event) {
        if (marked(event.getMessage())) getLogger().info("order chat A highest " + event.isCancelled());
    }

    @EventHandler(priority = EventPriority.HIGHEST, ignoreCancelled = true)
    public void permittedBlock(BlockBreakEvent event) {
        if (selected(event.getBlock())) getLogger().info("order block A highest " + event.isCancelled());
    }

    @EventHandler(priority = EventPriority.LOWEST)
    public void firstChat(AsyncPlayerChatEvent event) {
        if (event.getMessage().equals("order-pass")) event.setMessage("marked-pass");
        else if (event.getMessage().equals("order-stop")) event.setMessage("marked-stop");
        else return;
        event.setCancelled(true);
        getLogger().info("order chat A lowest " + event.isCancelled());
    }

    @EventHandler(priority = EventPriority.LOWEST)
    public void firstBlock(BlockBreakEvent event) {
        if (!selected(event.getBlock())) return;
        event.setCancelled(true);
        getLogger().info("order block A lowest " + event.isCancelled());
    }

    @EventHandler
    public void join(PlayerJoinEvent event) {
        getLogger().info("order join A normal " + event.getPlayer().getName());
    }

    @EventHandler(priority = EventPriority.MONITOR)
    public void finalQuit(PlayerQuitEvent event) {
        getLogger().info("order quit A monitor " + event.getPlayer().getName());
    }

    @EventHandler(priority = EventPriority.LOWEST)
    public void firstQuit(PlayerQuitEvent event) {
        getLogger().info("order quit A lowest " + event.getPlayer().getName());
    }
}
