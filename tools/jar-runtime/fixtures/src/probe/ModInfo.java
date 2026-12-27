package probe;

import java.util.ArrayList;
import java.util.Collection;
import java.util.HashSet;
import java.util.List;
import java.util.Optional;
import java.util.Set;
import net.fabricmc.api.ModInitializer;
import net.fabricmc.fabric.api.entity.event.v1.ServerPlayerEvents;
import net.fabricmc.loader.api.FabricLoader;
import net.fabricmc.loader.api.ModContainer;
import net.fabricmc.loader.api.metadata.ModMetadata;
import net.fabricmc.loader.api.metadata.Person;

public final class ModInfo implements ModInitializer {
    private static ModContainer original;

    @Override public void onInitialize() {
        original = FabricLoader.getInstance().getModContainer("modinfo").get();
        ModMetadata mine = original.getMetadata();
        System.out.println("mods self/" + mine.getId() + "/" + mine.getName() + "/"
            + mine.getVersion().getFriendlyString() + "/" + mine.getDescription());
        query();
        // При входе запрашиваем актуальный список после ручных замен модов.
        ServerPlayerEvents.JOIN.register(player -> query());
    }

    private static boolean validPeople(Collection<Person> people, String first, String second) {
        int count = 0;
        for (Person person : people) {
            if (!person.getName().equals(count == 0 ? first : second)) return false;
            count++;
        }
        return count == 2;
    }

    private static boolean validMetadata(ModContainer mod) {
        ModMetadata info = mod.getMetadata();
        if (!validPeople(info.getAuthors(), "Ира", "Alex")
                || !validPeople(info.getContributors(), "Лена", "Sam")
                || !info.containsCustomValue("probe:null") || !info.containsCustomValue("probe:enabled")
                || info.containsCustomValue("probe:missing")) return false;
        if (!"fabric".equals(info.getType()) || mod.getContainingMod().isPresent()) return false;
        FabricLoader loader = FabricLoader.getInstance();
        Collection<String> aliases = info.getProvides();
        if (aliases.size() != 2 || aliases.isEmpty() || aliases.contains(info.getId())
                || !aliases.contains("probe-legacy") || !aliases.contains("info_compat")
                || loader.isModLoaded("Probe-Legacy")) return false;
        int seen = 0;
        for (String id : aliases) {
            if (!id.equals(seen == 0 ? "probe-legacy" : "info_compat")
                    || !loader.isModLoaded(id) || loader.getModContainer(id).orElse(null) != mod) return false;
            seen++;
        }
        if (seen != 2) return false;
        Collection<ModContainer> children = mod.getContainedMods();
        if (!children.isEmpty() || children.size() != 0 || children.contains(mod)) return false;
        for (ModContainer child : children) return false;

        Collection<String> licenses = info.getLicense();
        if (licenses.size() != 2 || licenses.isEmpty() || licenses.contains("other")
                || !licenses.contains("LicenseRef-Probe-A") || !licenses.contains("LicenseRef-Probe-B"))
            return false;
        int count = 0;
        for (String license : licenses) {
            if (!license.equals(count == 0 ? "LicenseRef-Probe-A" : "LicenseRef-Probe-B")) return false;
            count++;
        }
        return count == 2;
    }

    private static void query() {
        FabricLoader loader = FabricLoader.getInstance();
        Collection<ModContainer> all = loader.getAllMods();
        ModContainer self = loader.getModContainer("modinfo").get();
        Optional<ModContainer> absent = loader.getModContainer("missing_probe");
        if (all.isEmpty() || !all.contains(original) || absent.isPresent() || absent.orElse(null) != null
                || !validMetadata(self))
            System.out.println("mods unexpected");
        System.out.println("mods query/" + all.size() + "/" + all.contains(self)
            + "/" + loader.isModLoaded("modinfo") + "/" + loader.isModLoaded("tunnels")
            + "/" + loader.isModLoaded("jarwelcome") + "/" + loader.isModLoaded("missing_probe"));
        int count = 0, mine = 0, tunnels = 0;
        for (ModContainer mod : all) {
            String id = mod.getMetadata().getId();
            count++;
            if (id.equals("modinfo")) mine++;
            if (id.equals("tunnels")) tunnels++;
        }
        List<String> names = new ArrayList<>();
        names.add("a");
        names.add("b");
        Set<String> unique = new HashSet<>();
        int checksum = 0;
        for (String name : names) {
            unique.add(name);
            checksum += name.length();
        }
        for (String name : unique) checksum += name.length();
        Iterable<String> again = unique;
        for (String name : again) checksum += name.length();
        System.out.println("mods iter/" + count + "/" + mine + "/" + tunnels + "/" + checksum);
        Optional<ModContainer> peer = loader.getModContainer("tunnels");
        if (peer.isPresent()) {
            ModMetadata info = peer.get().getMetadata();
            System.out.println("mods peer/" + info.getId() + "/" + info.getVersion().getFriendlyString());
        }
    }
}
