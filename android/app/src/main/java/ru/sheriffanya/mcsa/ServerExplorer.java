package ru.sheriffanya.mcsa;

import android.content.Context;
import android.content.SharedPreferences;
import android.content.res.ColorStateList;
import android.graphics.Typeface;
import android.text.Editable;
import android.text.TextWatcher;
import android.util.TypedValue;
import android.view.Gravity;
import android.view.View;
import android.view.inputmethod.InputMethodManager;
import android.widget.*;
import androidx.appcompat.widget.AppCompatEditText;
import androidx.recyclerview.widget.GridLayoutManager;
import androidx.recyclerview.widget.LinearLayoutManager;
import androidx.recyclerview.widget.RecyclerView;
import com.google.android.material.button.MaterialButton;
import com.google.android.material.color.MaterialColors;
import com.google.android.material.dialog.MaterialAlertDialogBuilder;
import java.util.List;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import java.util.function.Consumer;
import static android.view.ViewGroup.LayoutParams.MATCH_PARENT;
import static android.view.ViewGroup.LayoutParams.WRAP_CONTENT;

/** Один экран каталога. Путь и операции с файлами остаются у Activity и ServerFileStore. */
final class ServerExplorer extends LinearLayout {
    private static final String[] SORT={"По имени","По имени · Я–А","Сначала новые","Сначала большие"};
    private final int ink,muted,accent,soft,ripple;
    private final SharedPreferences preferences;
    private final LinearLayout toolbar,searchBar,actions;
    private final TextView count,sortButton,message;
    private final EditText query;
    private final ImageButton switchView;
    private final RecyclerView list;
    private final Consumer<ServerFileStore.Entry> open,more;
    private final ExecutorService worker=Executors.newSingleThreadExecutor();
    private ExplorerAdapter adapter;
    private List<ServerFileStore.Entry> source,visible;
    private int sort,generation;
    private boolean grid;
    private final Runnable filter=this::filterNow;

    ServerExplorer(Context context,String path,int ink,int muted,int accent,int onAccent,int background,
                   Runnable back,Consumer<String> navigate,Consumer<ServerFileStore.Entry> open,
                   Consumer<ServerFileStore.Entry> more,Runnable add,Runnable upload,Runnable refresh) {
        super(context);
        this.ink=ink;this.muted=muted;this.accent=accent;this.open=open;this.more=more;
        soft=MaterialColors.layer(background,ink,0.055f);
        TypedValue attr=new TypedValue();context.getTheme().resolveAttribute(android.R.attr.selectableItemBackground,attr,true);
        ripple=attr.resourceId;
        preferences=context.getSharedPreferences("server-explorer",Context.MODE_PRIVATE);
        grid=preferences.getBoolean("grid",false);sort=preferences.getInt("sort",0);
        if(sort<0||sort>=SORT.length) sort=0;
        setOrientation(VERTICAL);
        toolbar=row();toolbar.setMinimumHeight(dp(56));addView(toolbar);
        toolbar.addView(icon(R.drawable.explorer_back,"Назад",back));
        TextView title=label("Файлы сервера",getResources().getConfiguration().screenWidthDp<360?18:20,ink);
        title.setTypeface(Typeface.create("sans-serif-medium",Typeface.NORMAL));toolbar.addView(title,flex());
        toolbar.addView(icon(R.drawable.explorer_search,"Поиск",this::showSearch));
        switchView=icon(R.drawable.explorer_grid,"Сетка",this::toggleView);toolbar.addView(switchView);
        searchBar=row();searchBar.setMinimumHeight(dp(56));searchBar.setVisibility(GONE);addView(searchBar);
        searchBar.addView(icon(R.drawable.explorer_back,"Закрыть поиск",this::closeSearch));
        query=new AppCompatEditText(context);query.setHint("Поиск в папке");query.setSingleLine();query.setTextSize(17);
        query.setImeOptions(android.view.inputmethod.EditorInfo.IME_ACTION_SEARCH);
        query.setBackground(null);query.setMinHeight(dp(48));searchBar.addView(query,flex());
        query.addTextChangedListener(new TextWatcher() {
            public void beforeTextChanged(CharSequence s,int start,int count,int after) {}
            public void onTextChanged(CharSequence s,int start,int before,int count) {}
            public void afterTextChanged(Editable s) { generation++;removeCallbacks(filter);postDelayed(filter,120); }
        });
        addView(breadcrumbs(path,navigate));
        LinearLayout tools=row();tools.setPadding(dp(16),0,dp(8),0);addView(tools);
        count=label("",13,muted);tools.addView(count,flex());
        sortButton=label(SORT[sort],14,accent);sortButton.setContentDescription("Сортировка");
        sortButton.setCompoundDrawablesRelativeWithIntrinsicBounds(R.drawable.explorer_sort,0,0,0);
        sortButton.setCompoundDrawableTintList(ColorStateList.valueOf(accent));sortButton.setCompoundDrawablePadding(dp(6));
        sortButton.setPadding(dp(8),0,dp(8),0);sortButton.setMinHeight(dp(48));sortButton.setBackgroundResource(ripple);
        sortButton.setOnClickListener(v->new MaterialAlertDialogBuilder(context).setTitle("Сортировка")
            .setSingleChoiceItems(SORT,sort,(dialog,index)->{
                sort=index;preferences.edit().putInt("sort",sort).apply();sortButton.setText(SORT[sort]);
                dialog.dismiss();filterNow();
            }).setNegativeButton("Отмена",null).show());tools.addView(sortButton);
        FrameLayout panel=new FrameLayout(context);addView(panel,new LayoutParams(MATCH_PARENT,0,1));
        list=new RecyclerView(context);list.setItemAnimator(null);list.setVerticalScrollBarEnabled(true);
        panel.addView(list,new FrameLayout.LayoutParams(MATCH_PARENT,MATCH_PARENT));
        message=label("Читаем папку…",16,muted);message.setGravity(Gravity.CENTER);
        message.setPadding(dp(24),dp(8),dp(24),dp(8));message.setAccessibilityLiveRegion(ACCESSIBILITY_LIVE_REGION_POLITE);
        panel.addView(message,new FrameLayout.LayoutParams(MATCH_PARENT,WRAP_CONTENT,Gravity.CENTER));
        actions=row();actions.setPadding(dp(12),dp(8),dp(12),dp(8));actions.setBackgroundColor(soft);addView(actions);
        MaterialButton create=new MaterialButton(context);create.setAllCaps(false);create.setText("Добавить");
        create.setIconResource(R.drawable.explorer_add);create.setIconTint(ColorStateList.valueOf(onAccent));
        create.setIconGravity(MaterialButton.ICON_GRAVITY_TEXT_START);create.setTextColor(onAccent);
        create.setBackgroundTintList(ColorStateList.valueOf(accent));create.setCornerRadius(dp(12));
        create.setContentDescription("Добавить");create.setOnClickListener(v->add.run());actions.addView(create,flex());
        actions.addView(icon(R.drawable.explorer_upload,"Загрузить файл с телефона",upload));
        actions.addView(icon(R.drawable.explorer_refresh,"Обновить папку",refresh));
        actions.setVisibility(INVISIBLE);layoutItems();
    }

    private int dp(int n) { return Math.round(n*getResources().getDisplayMetrics().density); }
    private LayoutParams flex() { return new LayoutParams(0,WRAP_CONTENT,1); }
    private LinearLayout row() {
        LinearLayout row=new LinearLayout(getContext());row.setGravity(Gravity.CENTER_VERTICAL);return row;
    }
    private TextView label(String name,int size,int color) {
        TextView text=new TextView(getContext());text.setText(name);text.setTextSize(size);text.setTextColor(color);
        text.setGravity(Gravity.CENTER_VERTICAL);return text;
    }
    private ImageButton icon(int drawable,String description,Runnable click) {
        ImageButton button=new ImageButton(getContext());button.setLayoutParams(new LayoutParams(dp(48),dp(48)));
        button.setPadding(dp(12),dp(12),dp(12),dp(12));button.setBackgroundResource(ripple);
        button.setImageResource(drawable);button.setColorFilter(ink);button.setContentDescription(description);
        button.setOnClickListener(v->click.run());return button;
    }
    private HorizontalScrollView breadcrumbs(String path,Consumer<String> navigate) {
        HorizontalScrollView scroll=new HorizontalScrollView(getContext());scroll.setHorizontalScrollBarEnabled(false);
        scroll.setBackgroundColor(soft);LinearLayout trail=row();scroll.addView(trail);
        String[] parts=path.isEmpty()?new String[0]:path.split("/");String parent="";
        for(int i=-1;i<parts.length;i++) {
            if(i>=0) {
                parent=parent.isEmpty()?parts[i]:parent+"/"+parts[i];
                ImageView arrow=new ImageView(getContext());arrow.setImageResource(R.drawable.explorer_chevron);
                arrow.setColorFilter(muted);trail.addView(arrow,dp(16),dp(16));
            }
            final String target=parent;
            TextView part=label(i<0?"Сервер":parts[i],15,target.equals(path)?ink:accent);
            if(i<0) {
                part.setCompoundDrawablesRelativeWithIntrinsicBounds(R.drawable.explorer_home,0,0,0);
                part.setCompoundDrawableTintList(ColorStateList.valueOf(accent));part.setCompoundDrawablePadding(dp(8));
            }
            part.setPadding(i<0?dp(16):dp(8),0,dp(8),0);part.setSingleLine();part.setMinHeight(dp(48));
            if(!target.equals(path)) { part.setBackgroundResource(ripple);part.setOnClickListener(v->navigate.accept(target)); }
            trail.addView(part);
        }
        scroll.post(()->scroll.scrollTo(trail.getWidth(),0));return scroll;
    }
    boolean loaded() { return source!=null; }
    View actionBar() { return actions; }
    private void toggleView() {
        int first=((LinearLayoutManager)list.getLayoutManager()).findFirstVisibleItemPosition();
        grid=!grid;preferences.edit().putBoolean("grid",grid).apply();layoutItems();
        if(first>=0) list.scrollToPosition(first);
    }
    private void layoutItems() {
        switchView.setImageResource(grid?R.drawable.explorer_list:R.drawable.explorer_grid);
        switchView.setContentDescription(grid?"Список":"Сетка");
        int width=getResources().getConfiguration().screenWidthDp;
        int span=Math.max(2,width/(getResources().getConfiguration().fontScale>1.2f?152:106));
        list.setLayoutManager(grid?new GridLayoutManager(getContext(),span):new LinearLayoutManager(getContext()));
        adapter=new ExplorerAdapter(getContext(),grid,ink,muted,open,more);list.setAdapter(adapter);
        if(visible!=null) adapter.submit(visible);
    }
    void show(List<ServerFileStore.Entry> entries) {
        source=entries;actions.setVisibility(VISIBLE);filterNow();
    }
    void status(String text,boolean retry) {
        message.setText(text);message.setVisibility(VISIBLE);
        if(retry) {
            actions.setVisibility(VISIBLE);
            actions.getChildAt(0).setVisibility(GONE);actions.getChildAt(1).setVisibility(GONE);
        }
    }
    private void filterNow() {
        if(source==null||worker.isShutdown()) return;
        String needle=query.getText().toString().trim();int order=sort,request=++generation;
        worker.execute(()->{
            List<ServerFileStore.Entry> rows=ExplorerOrder.apply(source,needle,order);
            post(()->{
                if(request!=generation||worker.isShutdown()) return;
                visible=rows;adapter.submit(rows);list.scrollToPosition(0);
                count.setText(needle.isEmpty()?"Объектов: "+rows.size():"Найдено: "+rows.size());
                message.setVisibility(rows.isEmpty()?VISIBLE:GONE);
                message.setText(needle.isEmpty()?"Папка пуста.":"Ничего не найдено");
            });
        });
    }
    private void showSearch() {
        toolbar.setVisibility(GONE);searchBar.setVisibility(VISIBLE);query.requestFocus();
        query.post(()->getContext().getSystemService(InputMethodManager.class).showSoftInput(query,0));
    }
    boolean closeSearch() {
        if(searchBar.getVisibility()!=VISIBLE) return false;
        getContext().getSystemService(InputMethodManager.class).hideSoftInputFromWindow(query.getWindowToken(),0);
        query.setText("");searchBar.setVisibility(GONE);toolbar.setVisibility(VISIBLE);return true;
    }
    @Override protected void onDetachedFromWindow() {
        removeCallbacks(filter);worker.shutdownNow();super.onDetachedFromWindow();
    }
}
