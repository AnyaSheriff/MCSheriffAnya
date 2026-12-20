package probe.rights;

public final class Outside implements net.fabricmc.api.ModInitializer {
    @Override public void onInitialize() throws Exception {
        if (java.nio.file.Files.exists(java.nio.file.Path.of("shared/../private/seed.txt"))) {
            System.out.println("MCSA_OUTSIDE");
        }
    }
}
