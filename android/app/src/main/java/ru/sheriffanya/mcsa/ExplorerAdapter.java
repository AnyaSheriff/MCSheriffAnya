package ru.sheriffanya.mcsa;

import android.content.Context;
import android.text.TextUtils;
import android.util.TypedValue;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.widget.FrameLayout;
import android.widget.ImageButton;
import android.widget.ImageView;
import android.widget.LinearLayout;
import android.widget.TextView;
import androidx.recyclerview.widget.RecyclerView;
import java.text.NumberFormat;
import java.text.SimpleDateFormat;
import java.util.ArrayList;
import java.util.Collections;
import java.util.Date;
import java.util.List;
import java.util.Locale;
import java.util.function.Consumer;
import ru.sheriffanya.mcsa.ServerFileStore.Entry;
import static android.view.ViewGroup.LayoutParams.MATCH_PARENT;
import static android.view.ViewGroup.LayoutParams.WRAP_CONTENT;

final class ExplorerAdapter extends RecyclerView.Adapter<ExplorerAdapter.Holder> {
    private final boolean grid;
    private final int ink, muted, ripple, buttonRipple;
    private final float density;
    private final Consumer<Entry> open, more;
    private final SimpleDateFormat date;
    private final NumberFormat number;
    private List<Entry> items = Collections.emptyList();

    ExplorerAdapter(Context context, boolean grid, int ink, int muted,
                    Consumer<Entry> open, Consumer<Entry> more) {
        this.grid = grid;
        this.ink = ink;
        this.muted = muted;
        this.open = open;
        this.more = more;
        density = context.getResources().getDisplayMetrics().density;
        TypedValue value = new TypedValue();
        context.getTheme().resolveAttribute(android.R.attr.selectableItemBackground, value, true);
        ripple = value.resourceId;
        context.getTheme().resolveAttribute(android.R.attr.selectableItemBackgroundBorderless, value, true);
        buttonRipple = value.resourceId;
        Locale ru = new Locale("ru", "RU");
        date = new SimpleDateFormat("d MMM yyyy, HH:mm", ru);
        number = NumberFormat.getNumberInstance(ru);
        number.setMaximumFractionDigits(1);
    }

    void submit(List<Entry> entries) {
        int old = items.size();
        items = new ArrayList<>(entries);
        int count = items.size(), shared = Math.min(old, count);
        if (old > count) notifyItemRangeRemoved(count, old - count);
        if (shared > 0) notifyItemRangeChanged(0, shared, Boolean.TRUE);
        if (count > old) notifyItemRangeInserted(old, count - old);
    }

    @Override public int getItemCount() { return items.size(); }
    @Override public int getItemViewType(int position) { return grid ? 1 : 0; }
    private int dp(int n) { return Math.round(n * density); }

    @Override public Holder onCreateViewHolder(ViewGroup parent, int type) {
        return new Holder(new FrameLayout(parent.getContext()));
    }

    @Override public void onBindViewHolder(Holder h, int position) {
        Entry entry = items.get(position);
        int icon = icon(entry);
        if (icon != h.iconId) h.icon.setImageResource(h.iconId = icon);
        if (grid) ((GridName) h.name).bind(entry.name);
        else h.name.setText(entry.name);
        h.actions.setContentDescription("Действия: " + entry.name);
        String size = entry.directory ? "Папка" : size(entry.size);
        if (grid) h.detail.setText(size);
        else {
            String time = date.format(new Date(entry.modified * 1000L));
            h.detail.setText(entry.directory ? time : time + "  ·  " + size);
            h.line.setVisibility(position + 1 == items.size() ? View.GONE : View.VISIBLE);
        }
    }

    private String size(long bytes) {
        if (bytes < 1024) return bytes + " Б";
        double value = bytes / 1024.0;
        if (value < 1024) return number.format(value) + " КБ";
        value /= 1024;
        if (value < 1024) return number.format(value) + " МБ";
        return number.format(value / 1024) + " ГБ";
    }

    private static int icon(Entry e) {
        if (e.directory) return R.drawable.explorer_folder;
        switch (e.name.substring(e.name.lastIndexOf('.') + 1).toLowerCase(Locale.ROOT)) {
            case "toml": case "json": case "yml": case "yaml": case "properties":
            case "ini": case "cfg": case "xml": return R.drawable.explorer_config;
            case "zip": case "jar": case "gz": case "tar": case "rar": case "7z":
                return R.drawable.explorer_archive;
            case "jpg": case "jpeg": case "webp": case "png": case "gif": case "svg":
                return R.drawable.explorer_image;
            case "txt": case "log": case "md": case "csv": case "mcfunction": case "sh":
                return R.drawable.explorer_text;
            default: return R.drawable.explorer_binary;
        }
    }

    final class Holder extends RecyclerView.ViewHolder {
        final ImageView icon;
        final ImageButton actions;
        final TextView name, detail;
        final View line;
        int iconId;

        Holder(FrameLayout root) {
            super(root);
            Context c = root.getContext();
            root.setLayoutParams(new RecyclerView.LayoutParams(MATCH_PARENT, WRAP_CONTENT));
            root.setBackgroundResource(ripple);
            root.setMinimumHeight(dp(grid ? 120 : 68));
            root.setOnClickListener(v -> invoke(open));
            root.setOnLongClickListener(v -> invoke(more));
            root.setFocusable(true);

            icon = new ImageView(c);
            int side = dp(grid ? 52 : 40);
            FrameLayout.LayoutParams image = new FrameLayout.LayoutParams(side, side,
                    grid ? Gravity.TOP | Gravity.CENTER_HORIZONTAL : Gravity.START | Gravity.CENTER_VERTICAL);
            if (grid) { image.topMargin = dp(8);image.setMarginEnd(dp(6)); }
            else image.setMarginStart(dp(16));
            root.addView(icon, image);

            LinearLayout labels = new LinearLayout(c);
            labels.setOrientation(LinearLayout.VERTICAL);
            labels.setPaddingRelative(dp(grid ? 6 : 68), dp(grid ? 64 : 9),
                    dp(grid ? 6 : 52), dp(grid ? 12 : 9));
            name = grid ? new GridName(c) : new TextView(c);
            name.setTextSize(grid ? 14 : 16);
            name.setTextColor(ink);
            if (!grid) {
                name.setSingleLine();
                name.setEllipsize(TextUtils.TruncateAt.MIDDLE);
            }
            detail = new TextView(c);
            detail.setTextColor(muted);
            detail.setTextSize(grid ? 12 : 13);
            if (grid) detail.setGravity(Gravity.CENTER_HORIZONTAL);
            labels.addView(name, MATCH_PARENT, WRAP_CONTENT);
            labels.addView(detail, MATCH_PARENT, WRAP_CONTENT);
            root.addView(labels, new FrameLayout.LayoutParams(MATCH_PARENT, WRAP_CONTENT, Gravity.CENTER_VERTICAL));

            actions = new ImageButton(c);
            actions.setBackgroundResource(buttonRipple);
            actions.setImageResource(R.drawable.explorer_more);
            actions.setColorFilter(muted);
            actions.setPaddingRelative(dp(grid ? 20 : 12), dp(12), dp(grid ? 4 : 12), dp(12));
            actions.setOnClickListener(v -> invoke(more));
            root.addView(actions, new FrameLayout.LayoutParams(dp(48), dp(48),
                    Gravity.END | (grid ? Gravity.TOP : Gravity.CENTER_VERTICAL)));
            if (grid) line = null;
            else {
                line = new View(c);
                line.setBackgroundColor((muted & 0xffffff) | 0x24000000);
                FrameLayout.LayoutParams divider = new FrameLayout.LayoutParams(MATCH_PARENT, 1, Gravity.BOTTOM);
                divider.setMarginStart(dp(68));
                root.addView(line, divider);
            }
        }

        private boolean invoke(Consumer<Entry> action) {
            int position = getBindingAdapterPosition();
            if (position == RecyclerView.NO_POSITION) return false;
            action.accept(items.get(position));
            return true;
        }
    }

    // Android поддерживает MIDDLE только для одной строки. Сохраняем расширение на второй.
    private static final class GridName extends androidx.appcompat.widget.AppCompatTextView {
        private CharSequence original;
        private int lastWidth;

        GridName(Context context) {
            super(context);
            setGravity(Gravity.CENTER_HORIZONTAL);
            setMaxLines(2);
        }

        void bind(String text) {
            if (text.equals(original)) return;
            original = text;
            lastWidth = 0;
            setContentDescription(text);
            requestLayout();
        }

        @Override protected void onMeasure(int widthSpec, int heightSpec) {
            int width = MeasureSpec.getSize(widthSpec) - getCompoundPaddingLeft() - getCompoundPaddingRight();
            if (width > 0 && width != lastWidth && original != null) {
                lastWidth = width;
                CharSequence shown = original;
                int split = getPaint().breakText(original, 0, original.length(), true, width, null);
                if (split > 0 && split < original.length()) {
                    // Сначала пробуем переносить по границе слов или перед расширением.
                    for (int i=split;i>0;i--) {
                        if ((original.charAt(i)=='.'||original.charAt(i-1)=='-'||original.charAt(i-1)=='_')
                                && getPaint().measureText(original,i,original.length())<=width) { split=i;break; }
                    }
                    CharSequence tail = original.subSequence(split, original.length());
                    shown = original.subSequence(0, split) + "\n"
                            + TextUtils.ellipsize(tail, getPaint(), width, TextUtils.TruncateAt.MIDDLE);
                }
                setText(shown);
            }
            super.onMeasure(widthSpec, heightSpec);
        }
    }
}
