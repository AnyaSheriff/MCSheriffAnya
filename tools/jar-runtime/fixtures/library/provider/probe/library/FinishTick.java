package probe.library;

import net.fabricmc.fabric.api.event.lifecycle.v1.ServerTickEvents;
import net.minecraft.server.MinecraftServer;
import org.slf4j.LoggerFactory;

public final class FinishTick implements ServerTickEvents.EndTick {
    private static boolean reported;

    @Override public void onEndTick(MinecraftServer server) {
        if (!reported) {
            reported = true;
            LoggerFactory.getLogger("score_consumer").info("library tick");
        }
    }
}
