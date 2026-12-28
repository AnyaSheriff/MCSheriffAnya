package diagnostic;

import org.bukkit.event.EventHandler;
import org.bukkit.event.Listener;
import org.bukkit.event.player.PlayerJoinEvent;
import org.bukkit.plugin.PluginDescriptionFile;
import org.bukkit.plugin.java.JavaPlugin;

public final class PluginChecks extends JavaPlugin implements Listener {
    @Override public void onEnable() {
        PluginDescriptionFile description = getDescription();
        if (!"DiagnosticChecks".equals(description.getName())
                || !"1.0.0".equals(description.getVersion())
                || !"diagnostic.PluginChecks".equals(description.getMain())) {
            getLogger().warning("MCSA-BUKKIT unexpected plugin description");
            return;
        }
        getServer().getPluginManager().registerEvents(this, this);
        getLogger().info("MCSA-BUKKIT ready");
    }

    @EventHandler public void join(PlayerJoinEvent event) {
        System.out.println("MCSA-UUID " + event.getPlayer().getUniqueId().toString());
    }

    @Override public void onDisable() {
        getLogger().info("MCSA-BUKKIT stopped");
    }
}
