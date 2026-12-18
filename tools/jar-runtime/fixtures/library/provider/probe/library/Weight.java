package probe.library;

import net.fabricmc.fabric.api.event.lifecycle.v1.ServerTickEvents;
import net.minecraft.server.MinecraftServer;

// Этот класс используется как набор статических функций. Ни один мод
// не создаёт слушатель, поэтому его тело не требуется при переводе.
final class Weight implements ServerTickEvents.EndTick {
    @Override public void onEndTick(MinecraftServer server) {
        System.currentTimeMillis();
    }

    private Weight() {}

    static int fold(String input, int seed) {
        int value = seed;
        for (int i = 0; i < input.length(); i++) {
            value = value * 31 + (i + 1) * input.charAt(i);
        }
        return value;
    }
}
