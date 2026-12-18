package probe.consumer;

import net.fabricmc.api.DedicatedServerModInitializer;
import probe.library.ScorePoint;

public final class GeneratedConsumer implements DedicatedServerModInitializer {
    @Override public void onInitializeServer() {
        // Сгенерированный toString требует ObjectMethods, подменять его нельзя.
        System.out.println(new ScorePoint("Mira", 4L, 6).toString());
    }
}
