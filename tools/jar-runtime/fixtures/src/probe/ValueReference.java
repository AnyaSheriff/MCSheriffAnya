package probe;

import java.io.BufferedWriter;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.Paths;

// Запускается только при сборке проб. Этот класс не входит в JAR плагина.
public final class ValueReference {
    public static void main(String[] args) throws Exception {
        Path file = Paths.get(args[0]);
        Files.createDirectories(file.getParent());
        try (BufferedWriter out = Files.newBufferedWriter(file, StandardCharsets.UTF_8)) {
            for (int i = 0; i < 256; i++) {
                out.write(i + "\t" + ValueCases.eval(i) + "\n");
            }
        }
    }
}
