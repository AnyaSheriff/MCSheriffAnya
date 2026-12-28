package diagnostic;

import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collection;
import java.util.Collections;
import java.util.HashMap;
import java.util.HashSet;
import java.util.Iterator;
import java.util.List;
import java.util.Map;
import java.util.Optional;
import java.util.Set;
import net.fabricmc.loader.api.FabricLoader;
import net.fabricmc.loader.api.ModContainer;

public final class CollectionChecks {
    private CollectionChecks() {}

    public static boolean run(int n) {
        switch (n) {
            case 0: return lists();
            case 1: return sets();
            case 2: return maps();
            case 3: return factories();
            case 4: return flagsAndBytes();
            case 5: return numbers();
            case 6: return textAndReferences();
            case 7: return optionals();
            default: return false;
        }
    }

    private static boolean single(Iterator<String> it) {
        return it.hasNext() && "a".equals(it.next()) && !it.hasNext();
    }

    // У конкретных классов и интерфейсов разные записи в таблице методов.
    private static boolean lists() {
        ArrayList<String> a = new ArrayList<>(1);
        if (!a.isEmpty() || !a.add("a") || !single(a.iterator())) return false;
        a.addFirst("b");
        a.addLast("b");
        a.add(1, "c");
        if (a.size() != 4 || !a.contains("c") || !"a".equals(a.get(2))
                || !"b".equals(a.getFirst()) || !"b".equals(a.getLast())
                || a.indexOf("b") != 0 || a.lastIndexOf("b") != 3
                || !"b".equals(a.set(3, "d")) || !"b".equals(a.removeFirst())
                || !"d".equals(a.removeLast()) || !"c".equals(a.remove(0))
                || !a.remove("a") || !a.isEmpty() || !a.add("x")) return false;
        a.clear();
        List<String> b = new ArrayList<>();
        if (!a.isEmpty() || !b.add("a") || !single(b.iterator())) return false;
        b.addFirst("b");
        b.addLast("c");
        b.add(2, "b");
        if (b.size() != 4 || !b.contains("a") || !"a".equals(b.get(1))
                || !"b".equals(b.getFirst()) || !"c".equals(b.getLast())
                || b.indexOf("b") != 0 || b.lastIndexOf("b") != 2
                || !"b".equals(b.set(0, "d")) || !"d".equals(b.removeFirst())
                || !"c".equals(b.removeLast()) || !"b".equals(b.remove(1))
                || !b.remove("a") || !b.isEmpty() || !b.add("x")) return false;
        b.clear();
        return b.isEmpty();
    }

    private static boolean sets() {
        HashSet<String> a = new HashSet<>(1);
        if (!a.add("a") || a.add("a") || !a.contains("a") || a.size() != 1
                || !single(a.iterator()) || !a.remove("a") || a.remove("a")
                || !a.add("b")) return false;
        a.clear();
        Set<String> b = new HashSet<>();
        if (!a.isEmpty() || !b.add("a") || b.add("a") || !b.contains("a")
                || b.size() != 1 || !single(b.iterator()) || !b.remove("a")
                || b.remove("a") || !b.add("b")) return false;
        b.clear();
        Collection<String> c = b;
        Iterable<String> items = c;
        if (!b.isEmpty() || !c.add("a") || c.size() != 1 || !c.contains("a")
                || !single(c.iterator()) || !single(items.iterator())
                || !c.remove("a") || !c.isEmpty() || !c.add("b")) return false;
        c.clear();
        return c.isEmpty();
    }

    private static boolean maps() {
        HashMap<String, String> a = new HashMap<>(1);
        if (a.put("k", "a") != null || !a.containsKey("k") || !a.containsValue("a")
                || !"a".equals(a.putIfAbsent("k", "b")) || !"a".equals(a.get("k"))
                || !"d".equals(a.getOrDefault("missing", "d")) || a.size() != 1
                || a.replace("k", "b", "c") || !a.replace("k", "a", "b")
                || !"b".equals(a.replace("k", "c")) || a.remove("k", "b")
                || !a.remove("k", "c") || a.putIfAbsent("k", "d") != null
                || !"d".equals(a.remove("k")) || a.put("x", "y") != null) return false;
        a.clear();
        Map<String, String> b = new HashMap<>();
        if (!a.isEmpty() || b.putIfAbsent("k", "a") != null || b.size() != 1
                || !b.containsKey("k") || !b.containsValue("a") || !"a".equals(b.get("k"))
                || !"a".equals(b.getOrDefault("k", "d")) || !"a".equals(b.put("k", "b"))
                || !"b".equals(b.replace("k", "c")) || !b.replace("k", "c", "d")
                || b.remove("k", "c") || !"d".equals(b.remove("k"))
                || !b.isEmpty() || b.put("x", "y") != null) return false;
        b.clear();
        return b.isEmpty();
    }

    private static boolean ordered(List<String> values, int n, String last) {
        return values.size() == n && "a".equals(values.getFirst()) && last.equals(values.getLast());
    }

    private static boolean factories() {
        return Collections.emptyList().isEmpty() && single(Collections.singletonList("a").iterator())
                && List.of().isEmpty() && ordered(List.of("a"), 1, "a")
                && ordered(List.of("a","b"), 2, "b")
                && ordered(List.of("a","b","c"), 3, "c")
                && ordered(List.of("a","b","c","d"), 4, "d")
                && ordered(List.of("a","b","c","d","e"), 5, "e")
                && ordered(List.of("a","b","c","d","e","f"), 6, "f")
                && ordered(List.of("a","b","c","d","e","f","g"), 7, "g")
                && ordered(List.of("a","b","c","d","e","f","g","h"), 8, "h")
                && ordered(List.of("a","b","c","d","e","f","g","h","i"), 9, "i")
                && ordered(List.of("a","b","c","d","e","f","g","h","i","j"), 10, "j")
                && ordered(List.of("a","b","c","d","e","f","g","h","i","j","k"), 11, "k");
    }

    private static boolean flagsAndBytes() {
        boolean[] flags = new boolean[2];
        Arrays.fill(flags, true);
        Arrays.fill(flags, 1, 2, false);
        boolean[] saved = flags.clone();
        flags[0] = false;
        byte[] bytes = new byte[2];
        Arrays.fill(bytes, (byte) -1);
        Arrays.fill(bytes, 1, 2, (byte) 2);
        byte[] copy = bytes.clone();
        bytes[0] = 0;
        return Arrays.hashCode(saved) == 40359 && !Arrays.equals(saved, flags)
                && Arrays.equals(Arrays.copyOf(saved, 3), new boolean[]{true, false, false})
                && Arrays.equals(Arrays.copyOfRange(saved, 1, 2), new boolean[]{false})
                && Arrays.hashCode(copy) == 932 && !Arrays.equals(copy, bytes)
                && Arrays.equals(Arrays.copyOf(copy, 1), new byte[]{-1})
                && Arrays.equals(Arrays.copyOfRange(copy, 1, 3), new byte[]{2, 0});
    }

    private static boolean numbers() {
        short[] s = new short[2];
        Arrays.fill(s, (short) 1);
        Arrays.fill(s, 1, 2, (short) 2);
        short[] sc = s.clone();
        s[0] = 0;
        int[] i = new int[2];
        Arrays.fill(i, 1);
        Arrays.fill(i, 1, 2, 2);
        int[] ic = i.clone();
        i[0] = 0;
        long[] l = new long[2];
        Arrays.fill(l, 4294967296L);
        Arrays.fill(l, 1, 2, 2L);
        long[] lc = l.clone();
        l[0] = 0;
        return Arrays.hashCode(sc) == 994 && !Arrays.equals(sc, s)
                && Arrays.equals(Arrays.copyOf(sc, 1), new short[]{1})
                && Arrays.equals(Arrays.copyOfRange(sc, 1, 3), new short[]{2, 0})
                && Arrays.hashCode(ic) == 994 && !Arrays.equals(ic, i)
                && Arrays.equals(Arrays.copyOf(ic, 3), new int[]{1, 2, 0})
                && Arrays.equals(Arrays.copyOfRange(ic, 1, 2), new int[]{2})
                && Arrays.hashCode(lc) == 994 && !Arrays.equals(lc, l)
                && Arrays.equals(Arrays.copyOf(lc, 1), new long[]{4294967296L})
                && Arrays.equals(Arrays.copyOfRange(lc, 1, 3), new long[]{2, 0});
    }

    private static boolean textAndReferences() {
        char[] chars = new char[2];
        Arrays.fill(chars, 'a');
        Arrays.fill(chars, 1, 2, 'b');
        char[] saved = chars.clone();
        "xЯ".getChars(1, 2, chars, 1);
        String[] words = {"a", "b", "c"};
        String[] original = words.clone();
        System.arraycopy(words, 0, words, 1, 2);
        Object[] refs = {words};
        Object[] shallow = refs.clone();
        refs[0] = null;
        return shallow[0] == words && "b".equals(original[1]) && "c".equals(original[2])
                && "a".equals(words[1]) && "b".equals(words[2])
                && Arrays.hashCode(saved) == 4066 && Arrays.equals(saved, "ab".toCharArray())
                && Arrays.equals(Arrays.copyOf(saved, 1), new char[]{'a'})
                && Arrays.equals(Arrays.copyOfRange(saved, 1, 3), new char[]{'b', 0})
                && "aЯ".equals(String.copyValueOf(chars)) && "Я".equals(String.copyValueOf(chars, 1, 1))
                && "ab".equals(String.valueOf(saved)) && "b".equals(String.valueOf(saved, 1, 1));
    }

    private static boolean optionals() {
        FabricLoader loader = FabricLoader.getInstance();
        Optional<ModContainer> self = loader.getModContainer("mcsa_diagnostic");
        Optional<ModContainer> missing = loader.getModContainer("mcsa_diagnostic_absent");
        return self.isPresent() && !self.isEmpty() && missing.isEmpty() && !missing.isPresent()
                && self.get() != null && self.orElseThrow() == self.get()
                && self.orElse(null) == self.get() && missing.orElse(self.get()) == self.get();
    }
}
