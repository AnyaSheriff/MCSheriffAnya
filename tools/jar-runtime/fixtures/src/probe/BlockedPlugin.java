package probe;
public final class BlockedPlugin extends org.bukkit.plugin.java.JavaPlugin {
    @Override public void onEnable() {
        getLogger().info("forbidden action leaked");
        System.currentTimeMillis();
    }
}
