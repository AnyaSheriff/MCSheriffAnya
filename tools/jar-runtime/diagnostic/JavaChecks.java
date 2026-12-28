package diagnostic;

import java.util.Objects;

public final class JavaChecks {
    private JavaChecks() {}

    public static boolean run(int n) {
        switch (n) {
            case 0: return strings();
            case 1: return searchAndFormat();
            case 2: return builders();
            case 3: return integers();
            case 4: return longs();
            case 5: return boxes();
            case 6: return arithmetic();
            case 7: return division();
            default: return false;
        }
    }

    private static boolean strings() {
        String s = "Abc";
        String padded = "  Abc\t";
        return s.length() == 3 && "".isEmpty() && " \t".isBlank() && !s.isBlank()
            && s.charAt(1) == 'b' && s.codePointAt(2) == 99
            && !s.equals("abc") && s.equalsIgnoreCase("aBC") && s.compareTo("Abd") < 0
            && s.contains("bc") && s.startsWith("Ab") && s.startsWith("bc", 1)
            && s.endsWith("c") && s.hashCode() == 65602
            && s.concat("d").equals("Abcd") && s.substring(1).equals("bc")
            && s.substring(0, 2).equals("Ab") && s.subSequence(1, 2).toString().equals("b")
            && s.replace('b', 'X').equals("AXc") && s.replace("bc", "xyZ").equals("AxyZ")
            && padded.trim().equals(s) && padded.strip().equals(s)
            && padded.stripLeading().equals("Abc\t") && padded.stripTrailing().equals("  Abc")
            && s.toLowerCase().equals("abc") && s.toUpperCase().equals("ABC")
            && s.toString().equals("Abc");
    }

    private static boolean searchAndFormat() {
        String s = "ab:ab";
        return s.indexOf('b') == 1 && s.indexOf('b', 2) == 4
            && s.indexOf("ab") == 0 && s.indexOf("ab", 1) == 3 && s.indexOf("ba") == -1
            && s.lastIndexOf('a') == 3 && s.lastIndexOf('a', 2) == 0
            && s.lastIndexOf("ab") == 3 && s.lastIndexOf("ab", 1) == 0
            && String.valueOf(-42).equals("-42") && String.valueOf(5000000000L).equals("5000000000")
            && String.valueOf(false).equals("false") && String.valueOf('X').equals("X")
            && String.valueOf((Object) s).equals("ab:ab");
    }

    private static boolean builders() {
        CharSequence seq = "xyz";
        StringBuilder b = new StringBuilder(24);
        if (!b.isEmpty() || !new StringBuilder().isEmpty()) return false;
        b.append("a").append('b').append(12).append(34L).append(true)
            .append((Object) "!").append(seq).append(seq, 1, 3);
        return b.length() == 16 && b.charAt(1) == 'b' && b.codePointAt(0) == 97
            && b.toString().equals("ab1234true!xyzyz") && b.substring(10).equals("!xyzyz")
            && b.substring(2, 6).equals("1234") && b.subSequence(6, 10).toString().equals("true")
            && new StringBuilder("abc").toString().equals("abc")
            && new StringBuilder(seq).toString().equals("xyz")
            && seq.length() == 3 && !seq.isEmpty() && seq.charAt(1) == 'y'
            && seq.subSequence(0, 2).toString().equals("xy");
    }

    private static boolean integers() {
        Integer i = Integer.valueOf(-321);
        return Integer.parseInt("-321") == -321 && Integer.parseInt("7f", 16) == 127
            && Integer.toString(-321).equals("-321") && Integer.toString(-31, 16).equals("-1f")
            && Integer.parseUnsignedInt("4294967295") == -1
            && Integer.parseUnsignedInt("80000000", 16) == Integer.MIN_VALUE
            && Integer.toUnsignedString(-1).equals("4294967295")
            && Integer.toUnsignedString(-2, 16).equals("fffffffe")
            && Integer.toHexString(-1).equals("ffffffff") && Integer.toBinaryString(13).equals("1101")
            && Integer.toOctalString(65).equals("101") && i.equals(Integer.valueOf(-321))
            && i.hashCode() == -321 && i.toString().equals("-321")
            && i.intValue() == -321 && i.longValue() == -321L;
    }

    private static boolean longs() {
        Long l = Long.valueOf(4294967298L);
        return Long.parseLong("4294967298") == 4294967298L && Long.parseLong("100000002", 16) == 4294967298L
            && Long.toString(-5000000000L).equals("-5000000000") && Long.toString(255L, 16).equals("ff")
            && Long.parseUnsignedLong("18446744073709551615") == -1L
            && Long.parseUnsignedLong("8000000000000000", 16) == Long.MIN_VALUE
            && Long.toUnsignedString(-1L).equals("18446744073709551615")
            && Long.toUnsignedString(-2L, 16).equals("fffffffffffffffe")
            && Long.toHexString(4294967298L).equals("100000002") && Long.toBinaryString(10L).equals("1010")
            && Long.toOctalString(63L).equals("77") && l.equals(Long.valueOf(4294967298L))
            && l.hashCode() == 3 && l.toString().equals("4294967298")
            && l.intValue() == 2 && l.longValue() == 4294967298L;
    }

    private static boolean boxes() {
        Boolean b = Boolean.valueOf(true);
        Number i = Integer.valueOf(-17);
        Number l = Long.valueOf(4294967297L);
        Object o = b;
        return Boolean.parseBoolean("TrUe") && !Boolean.parseBoolean("1")
            && Boolean.toString(false).equals("false") && !b.equals(Boolean.valueOf(false))
            && b.hashCode() == 1231 && b.toString().equals("true") && b.booleanValue()
            && i.intValue() == -17 && i.longValue() == -17L
            && l.intValue() == 1 && l.longValue() == 4294967297L
            && Objects.requireNonNull(o) == o;
    }

    private static boolean arithmetic() {
        return Math.abs(-7) == 7 && Math.abs(-8L) == 8L
            && Math.absExact(-9) == 9 && Math.absExact(-10L) == 10L
            && Math.addExact(7, -3) == 4 && Math.addExact(4294967296L, 2L) == 4294967298L
            && Math.clamp(9L, 1, 5) == 5 && Math.clamp(-2L, 1L, 5L) == 1L
            && Math.decrementExact(0) == -1 && Math.decrementExact(1L) == 0L
            && Math.incrementExact(-1) == 0 && Math.incrementExact(2L) == 3L
            && Math.max(-2, 1) == 1 && Math.max(8L, 7L) == 8L
            && Math.min(-2, 1) == -2 && Math.min(8L, 7L) == 7L
            && Math.multiplyExact(-3, 5) == -15 && Math.multiplyExact(3000000000L, 2) == 6000000000L
            && Math.multiplyExact(-3L, -7L) == 21L && Math.multiplyFull(70000, 70000) == 4900000000L
            && Math.multiplyHigh(-3L, 5L) == -1L && Math.unsignedMultiplyHigh(-1L, 2L) == 1L
            && Math.negateExact(3) == -3 && Math.negateExact(-4L) == 4L
            && Math.subtractExact(3, 8) == -5 && Math.subtractExact(9L, 6L) == 3L
            && Math.toIntExact(-123L) == -123;
    }

    private static boolean division() {
        return Math.divideExact(-7, 3) == -2 && Math.divideExact(7L, -3L) == -2L
            && Math.ceilDiv(7, 3) == 3 && Math.ceilDiv(-7L, 3) == -2 && Math.ceilDiv(7L, -3L) == -2
            && Math.ceilDivExact(-7, -3) == 3 && Math.ceilDivExact(7L, 3L) == 3L
            && Math.ceilMod(7, 3) == -2 && Math.ceilMod(-7L, 3) == -1 && Math.ceilMod(7L, -3L) == 1L
            && Math.floorDiv(-7, 3) == -3 && Math.floorDiv(7L, -3) == -3 && Math.floorDiv(7L, 3L) == 2L
            && Math.floorDivExact(-7, 3) == -3 && Math.floorDivExact(7L, -3L) == -3L
            && Math.floorMod(-7, 3) == 2 && Math.floorMod(7L, -3) == -2 && Math.floorMod(7L, 3L) == 1L;
    }
}
