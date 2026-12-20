package net.kyori.adventure.text.serializer;

import net.kyori.adventure.text.Component;

// https://jd.advntr.dev/api/4.25.0/net/kyori/adventure/text/serializer/ComponentSerializer.html
public interface ComponentSerializer<I extends Component, O extends Component, R>
        extends ComponentEncoder<I, R>, ComponentDecoder<R, O> {
}
