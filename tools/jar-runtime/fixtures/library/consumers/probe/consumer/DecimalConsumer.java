package probe.consumer;

import net.fabricmc.api.DedicatedServerModInitializer;

public final class DecimalConsumer implements DedicatedServerModInitializer {
    @Override public void onInitializeServer() {
        double third = 1.0 / 3.0;
        System.out.println("decimal/" + third);
    }
}
