package ru.sheriffanya.mcsa;

import android.icu.text.Collator;
import android.icu.text.RuleBasedCollator;
import java.util.ArrayList;
import java.util.List;
import java.util.Locale;

final class ExplorerOrder {
    private ExplorerOrder() {}

    static List<ServerFileStore.Entry> apply(List<ServerFileStore.Entry> source,String query,int sort) {
        String needle=query.toLowerCase(Locale.ROOT);
        List<ServerFileStore.Entry> result=new ArrayList<>(source.size());
        for(ServerFileStore.Entry entry:source) {
            if(needle.isEmpty()||entry.name.toLowerCase(Locale.ROOT).contains(needle)) result.add(entry);
        }
        RuleBasedCollator names=(RuleBasedCollator)Collator.getInstance(Locale.forLanguageTag("ru"));
        names.setStrength(Collator.SECONDARY);
        names.setNumericCollation(true);
        result.sort((a,b)->{
            if(a.directory!=b.directory) return a.directory?-1:1;
            if(sort==2&&a.modified!=b.modified) return Long.compare(b.modified,a.modified);
            if(sort==3&&a.size!=b.size) return Long.compare(b.size,a.size);
            return sort==1?names.compare(b.name,a.name):names.compare(a.name,b.name);
        });
        return result;
    }
}
