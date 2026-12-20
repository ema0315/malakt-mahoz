package app.malakt.mobile;

import android.app.Activity;
import android.os.Bundle;
import android.webkit.JavascriptInterface;
import android.webkit.WebResourceRequest;
import android.webkit.WebView;
import android.webkit.WebViewClient;
import java.io.File;

public final class Main extends Activity {
    static {
        System.loadLibrary("malakt_mobile");
    }

    private static native String call(String path, String request);
    private WebView view;
    private String path;

    public final class Bridge {
        @JavascriptInterface
        public String call(String request) {
            return Main.call(path, request);
        }
    }

    @Override
    public void onCreate(Bundle state) {
        super.onCreate(state);
        path = new File(getFilesDir(), "data.sqlite3").getAbsolutePath();
        view = new WebView(this);
        view.getSettings().setAllowFileAccess(false);
        view.getSettings().setAllowContentAccess(false);
        view.getSettings().setBlockNetworkLoads(true);
        view.getSettings().setJavaScriptEnabled(true);
        view.setWebViewClient(new WebViewClient() {
            @Override
            public boolean shouldOverrideUrlLoading(WebView web, WebResourceRequest request) {
                return true;
            }
        });
        view.setOnApplyWindowInsetsListener((v, insets) -> {
            v.setPadding(insets.getSystemWindowInsetLeft(), insets.getSystemWindowInsetTop(),
                insets.getSystemWindowInsetRight(), insets.getSystemWindowInsetBottom());
            return insets;
        });
        view.addJavascriptInterface(new Bridge(), "Malakt");
        setContentView(view);
        view.loadUrl("file:///android_asset/index.html");
    }

    @Override
    protected void onStop() {
        super.onStop();
        call(path, "{\"op\":\"cancel\"}");
    }

    @Override
    protected void onDestroy() {
        view.destroy();
        super.onDestroy();
    }
}
