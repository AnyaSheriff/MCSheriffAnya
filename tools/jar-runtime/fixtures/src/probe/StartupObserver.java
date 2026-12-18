package probe;

import net.fabricmc.api.ModInitializer;
import net.fabricmc.fabric.api.event.lifecycle.v1.ServerLifecycleEvents;
import net.fabricmc.loader.api.FabricLoader;

public final class StartupObserver implements ModInitializer {
    @Override public void onInitialize() {
        ServerLifecycleEvents.SERVER_STARTED.register(server -> {
            FabricLoader loader = FabricLoader.getInstance();
            System.out.println("startup peers/" + loader.isModLoaded("alpha_fault")
                + "/" + loader.isModLoaded("beta_healthy"));
        });
    }
}
