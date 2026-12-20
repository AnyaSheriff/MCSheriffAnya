package probe.rights;

import java.net.URI;
import java.net.http.HttpClient;
import java.net.http.HttpRequest;
import java.net.http.HttpResponse;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.Paths;

final class Operations {
    static void file(String owner) throws Exception {
        Path shared = Paths.get("shared");
        if (!"mcsa-test-seed".equals(Files.readString(shared.resolve("seed.txt")))) return;
        Path folder = Path.of("shared", owner);
        if (Files.exists(folder)) return;
        Files.createDirectories(folder);
        if (!Files.isDirectory(folder)) return;
        Path file = folder.resolve(Path.of("тест.txt"));
        Files.writeString(file, "Юникод/" + owner);
        String data = Files.readString(file);
        Files.delete(file);
        if (Files.deleteIfExists(file) || !Files.deleteIfExists(folder)) return;
        System.out.println("MCSA_FILE/" + owner + "/" + data);
    }

    static void http(String owner) throws Exception {
        HttpClient client = HttpClient.newHttpClient();
        URI uri = URI.create("http://127.0.0.1:26980/" + owner);
        HttpRequest get = HttpRequest.newBuilder(uri).GET().build();
        HttpResponse<String> reply = client.send(get, HttpResponse.BodyHandlers.ofString());
        String token = reply.body();
        if (reply.statusCode() != 200 || !"mcsa-test-reply".equals(token)) return;
        HttpRequest post = HttpRequest.newBuilder(uri).POST(HttpRequest.BodyPublishers.ofString(token)).build();
        HttpResponse<String> result = client.send(post, HttpResponse.BodyHandlers.ofString());
        String data = result.body();
        System.out.println("MCSA_HTTP/" + owner + "/" + result.statusCode() + "/" + data);
    }
}
