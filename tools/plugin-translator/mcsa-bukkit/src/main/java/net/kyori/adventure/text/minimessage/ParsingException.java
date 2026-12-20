package net.kyori.adventure.text.minimessage;

/**
 * Открытый тип ошибки MiniMessage для обработчиков в плагинах.
 * https://jd.advntr.dev/text-minimessage/4.25.0/net/kyori/adventure/text/minimessage/ParsingException.html
 */
public abstract class ParsingException extends RuntimeException {
    private static final long serialVersionUID = 1L;
    public static final int LOCATION_UNKNOWN = -1;

    protected ParsingException(String message) { super(message); }
    protected ParsingException(String message, Throwable cause) { super(message, cause); }
    protected ParsingException(String message, Throwable cause, boolean suppression, boolean trace) {
        super(message, cause, suppression, trace);
    }

    public abstract String detailMessage();
    public abstract String originalText();
    public abstract int startIndex();
    public abstract int endIndex();
}
