package probe.rights;

public final class PluginFiles extends org.bukkit.plugin.java.JavaPlugin {
    @Override public void onEnable() throws Exception {
        Operations.file("books");
    }
}
