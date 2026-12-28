package diagnostic;

import java.util.ArrayList;
import java.util.HashSet;
import java.util.Optional;
import net.fabricmc.api.DedicatedServerModInitializer;
import net.fabricmc.api.EnvType;
import net.fabricmc.api.ModInitializer;
import net.fabricmc.fabric.api.command.v2.CommandRegistrationCallback;
import net.fabricmc.fabric.api.entity.event.v1.ServerPlayerEvents;
import net.fabricmc.fabric.api.event.lifecycle.v1.ServerLifecycleEvents;
import net.fabricmc.fabric.api.event.lifecycle.v1.ServerTickEvents;
import net.fabricmc.fabric.api.event.player.PlayerBlockBreakEvents;
import net.fabricmc.fabric.api.networking.v1.ServerPlayConnectionEvents;
import net.fabricmc.loader.api.FabricLoader;
import net.fabricmc.loader.api.ModContainer;
import net.fabricmc.loader.api.Version;
import net.fabricmc.loader.api.metadata.ModMetadata;
import net.fabricmc.loader.api.metadata.Person;

// На каждом такте проверяется один пункт. После сводки остаются только
// события, которым нужны игрок, разрушение блока или остановка сервера.
public final class Diagnostics implements ModInitializer, DedicatedServerModInitializer {
    private static int stage, failed, step, phase, heads, starts, ends, returns;
    private static boolean order = true;
    private static final String ID = "mcsa_diagnostic";
    private static final int LAST = 40;

    private static void advance(int expected) {
        if (stage != expected) order = false;
        stage++;
    }

    public static void head() {
        if (step >= LAST) return;
        if (phase != 0) order = false;
        heads++;
        phase = 1;
    }

    public static void tail() {
        if (step >= LAST) return;
        if (phase != 3) order = false;
        returns++;
        phase = 0;
        next();
    }

    @Override public void onInitialize() {
        System.out.println("MCSA-CHECK BEGIN " + Profile.NAME);
        advance(0);
        CommandRegistrationCallback.EVENT.register((dispatcher, registry, environment) -> advance(2));
        ServerLifecycleEvents.SERVER_STARTING.register(server -> advance(3));
        ServerLifecycleEvents.SERVER_STARTED.register(server -> advance(4));
        ServerLifecycleEvents.SERVER_STOPPING.register(server -> System.out.println("MCSA-EVENT stopping"));
        ServerLifecycleEvents.SERVER_STOPPED.register(server -> System.out.println("MCSA-EVENT stopped"));
        ServerTickEvents.START_SERVER_TICK.register(server -> {
            if (step < LAST) {
                if (phase != (Profile.MIXIN ? 1 : 0)) order = false;
                starts++;
                phase = 2;
            }
        });
        ServerTickEvents.END_SERVER_TICK.register(server -> {
            if (step < LAST) {
                if (phase != 2) order = false;
                ends++;
                phase = 3;
                if (!Profile.MIXIN) { phase = 0; next(); }
            }
        });
    }

    @Override public void onInitializeServer() {
        advance(1);
        ServerPlayConnectionEvents.JOIN.register((handler, sender, server) -> System.out.println("MCSA-EVENT play-join"));
        ServerPlayConnectionEvents.DISCONNECT.register((handler, server) -> System.out.println("MCSA-EVENT play-leave"));
        ServerPlayerEvents.JOIN.register(player -> System.out.println("MCSA-EVENT player-join"));
        ServerPlayerEvents.LEAVE.register(player -> System.out.println("MCSA-EVENT player-leave"));
        PlayerBlockBreakEvents.BEFORE.register((world, player, pos, state, entity) -> {
            System.out.println("MCSA-EVENT before-break");
            return true;
        });
        PlayerBlockBreakEvents.AFTER.register((world, player, pos, state, entity) -> System.out.println("MCSA-EVENT after-break"));
        PlayerBlockBreakEvents.CANCELED.register((world, player, pos, state, entity) -> System.out.println("MCSA-EVENT canceled-break"));
    }

    private static boolean people(ModMetadata meta) {
        int count = 0;
        for (Person author : meta.getAuthors()) if (author.getName().equals("MCSA")) count++;
        for (Person contributor : meta.getContributors()) if (contributor.getName().equals("Probe")) count++;
        return count == 2 && meta.getLicense().contains("LicenseRef-Probe");
    }

    private static void check(String label, boolean ok) {
        if (!ok) failed++;
        System.out.println("MCSA-CHECK " + step + " " + label + (ok ? " PASS" : " FAIL"));
    }

    private static void next() {
        step++;
        FabricLoader loader = FabricLoader.getInstance();
        Optional<ModContainer> self = loader.getModContainer(ID);
        switch (step) {
            case 1: check("startup-order", stage == 5 && order); break;
            case 2: check("environment", loader.getEnvironmentType() == EnvType.SERVER); break;
            case 3: check("loader", loader.isModLoaded(ID) && self.isPresent()); break;
            case 4: check("metadata", self.isPresent() && ID.equals(self.get().getMetadata().getId())); break;
            case 5: check("version", self.isPresent() && "1.0.0".equals(self.get().getMetadata().getVersion().getFriendlyString())); break;
            case 6: check("alias", self.isPresent() && loader.getModContainer("mcsa_probe_alias").orElse(null) == self.get()); break;
            case 7: check("custom", self.isPresent() && self.get().getMetadata().containsCustomValue("probe:enabled")); break;
            case 8: check("enumeration", self.isPresent() && loader.getAllMods().contains(self.get())); break;
            case 9: check("strings", "Ядро".substring(1).equals("дро")); break;
            case 10: check("math", Math.max(ends, -1) == 10 && Math.abs(-42) == 42); break;
            case 11:
                ArrayList<String> list = new ArrayList<>();
                list.add("test");
                check("list", list.size() == 1 && "test".equals(list.get(0))); break;
            case 12:
                HashSet<String> set = new HashSet<>();
                check("set", set.add(ID) && !set.add(ID) && set.contains(ID)); break;
            case 13: check("tick-start", starts == step); break;
            case 14: check("tick-end", ends == starts && ends == step); break;
            case 15:
                if (Profile.MIXIN) check("inject-head", heads == starts && heads == step);
                else System.out.println("MCSA-CHECK 15 inject-head SKIP");
                break;
            case 16:
                if (Profile.MIXIN) check("inject-return", returns == ends && returns == step && order);
                else System.out.println("MCSA-CHECK 16 inject-return SKIP");
                break;
            case 33:
                check("containers", self.isPresent() && !loader.isDevelopmentEnvironment()
                    && self.get().getContainingMod().isEmpty() && self.get().getContainedMods().isEmpty()); break;
            case 34:
                check("description", self.isPresent() && "fabric".equals(self.get().getMetadata().getType())
                    && "MCSA Diagnostic".equals(self.get().getMetadata().getName())
                    && "API test".equals(self.get().getMetadata().getDescription())
                    && self.get().getMetadata().getProvides().contains("mcsa_probe_alias")); break;
            case 35: check("people", self.isPresent() && people(self.get().getMetadata())); break;
            case 36:
                System.out.println((Object) "MCSA-PRINT");
                System.out.println(true);
                System.out.println(36);
                System.out.println();
                check("output", order && phase == 0 && starts == step && ends == step); break;
            case 37:
                EnvType[] first = EnvType.values();
                EnvType[] second = EnvType.values();
                boolean valid = first.length == 2 && first[0] == EnvType.CLIENT && first[1] == EnvType.SERVER;
                first[0] = EnvType.SERVER;
                check("environments", valid && first != second && second[0] == EnvType.CLIENT); break;
            case 38:
                check("environment-name", EnvType.valueOf("SERVER") == loader.getEnvironmentType()
                    && EnvType.valueOf("CLIENT") == EnvType.CLIENT); break;
            case 39: check("game-version", "26.3".equals(loader.getRawGameVersion())); break;
            case 40:
                check("version-parse", "1.2.3-beta+7".equals(Version.parse("1.2.3-beta+7").getFriendlyString())
                    && "snapshot".equals(Version.parse("snapshot").getFriendlyString())); break;
            default:
                if (step <= 24) check("java-" + (step-17), JavaChecks.run(step-17));
                else check("collection-" + (step-25), CollectionChecks.run(step-25));
                break;
        }
        if (step == LAST) {
            if (!order || starts != LAST || ends != LAST || (Profile.MIXIN && (heads != LAST || returns != LAST))) failed++;
            System.out.println("MCSA-CHECK DONE failed=" + failed + " skipped=" + (Profile.MIXIN ? 0 : 2));
        }
    }
}
