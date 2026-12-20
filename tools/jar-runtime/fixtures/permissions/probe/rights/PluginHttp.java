package probe.rights;

public final class PluginHttp extends org.bukkit.plugin.java.JavaPlugin {
    @Override public void onEnable() throws Exception {
        Operations.http("webhook");
    }
}
