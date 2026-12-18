package probe;
public final class CyclePlugin extends org.bukkit.plugin.java.JavaPlugin {
    @Override public void onEnable() { recurse(0); }
    private void recurse(int n) { recurse(n + 1); }
}
