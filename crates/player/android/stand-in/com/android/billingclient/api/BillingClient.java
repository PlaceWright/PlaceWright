package com.android.billingclient.api;

import android.app.Activity;
import android.app.AlertDialog;
import android.content.Context;
import android.content.SharedPreferences;
import android.os.Handler;
import android.os.Looper;
import android.os.Process;
import android.util.Base64;
import java.io.IOException;
import java.io.InputStream;
import java.security.GeneralSecurityException;
import java.security.KeyFactory;
import java.security.PrivateKey;
import java.security.Signature;
import java.security.spec.PKCS8EncodedKeySpec;
import java.util.ArrayList;
import java.util.List;
import java.util.UUID;
import org.json.JSONException;
import org.json.JSONObject;

/**
 * In place of Google's billing library, for trying a game's purchases on a phone with no Google
 * and no money: scripts/android-build.sh --stand-in. It has what {@code Billing} uses, by
 * Google's public documentation. Its screen asks how the sale is to go, and what was bought is
 * kept in the app's own settings until it is consumed, as Google keeps it. It has no subscriptions:
 * only a game server acknowledges one, with Google.
 */
public final class BillingClient {
    public static final class BillingResponseCode {
        public static final int FEATURE_NOT_SUPPORTED = -2;
        public static final int SERVICE_DISCONNECTED = -1;
        public static final int OK = 0;
        public static final int USER_CANCELED = 1;
        public static final int ITEM_UNAVAILABLE = 4;
        public static final int ERROR = 6;
        public static final int ITEM_ALREADY_OWNED = 7;
        public static final int ITEM_NOT_OWNED = 8;
    }

    public static final class ProductType {
        public static final String INAPP = "inapp";
        public static final String SUBS = "subs";
    }

    /** How long a payment that is made later takes. */
    private static final long LATER_MS = 20_000;

    private final Context context;
    private final PurchasesUpdatedListener listener;
    private final Handler main = new Handler(Looper.getMainLooper());
    private final PrivateKey key;

    private BillingClient(Builder from) {
        context = from.context.getApplicationContext();
        listener = from.listener;
        try (InputStream file = context.getAssets().open("stand-in.key")) {
            byte[] der = Base64.decode(new String(file.readAllBytes()), Base64.DEFAULT);
            key = KeyFactory.getInstance("RSA").generatePrivate(new PKCS8EncodedKeySpec(der));
        } catch (IOException | GeneralSecurityException error) {
            throw new IllegalStateException(error);
        }
    }

    public static Builder newBuilder(Context context) {
        return new Builder(context);
    }

    public static final class Builder {
        private final Context context;
        private PurchasesUpdatedListener listener;

        private Builder(Context context) {
            this.context = context;
        }

        public Builder setListener(PurchasesUpdatedListener listener) {
            this.listener = listener;
            return this;
        }

        public Builder enablePendingPurchases(PendingPurchasesParams params) {
            return this;
        }

        public Builder enableAutoServiceReconnection() {
            return this;
        }

        public BillingClient build() {
            return new BillingClient(this);
        }
    }

    /** As Google's library does, it answers on a thread of its own. */
    private static void answer(Runnable answer) {
        new Thread(answer).start();
    }

    private static BillingResult ok() {
        return BillingResult.of(BillingResponseCode.OK);
    }

    public void startConnection(BillingClientStateListener listener) {
        answer(() -> listener.onBillingSetupFinished(ok()));
    }

    public void queryProductDetailsAsync(
            QueryProductDetailsParams params, ProductDetailsResponseListener listener) {
        List<ProductDetails> found = new ArrayList<>();
        for (QueryProductDetailsParams.Product product : params.products) {
            if (product.type.equals(ProductType.INAPP)) {
                found.add(new ProductDetails(product.id));
            }
        }
        answer(
                () ->
                        listener.onProductDetailsResponse(
                                ok(), new QueryProductDetailsResult(found)));
    }

    // What was bought, each by its token.

    private SharedPreferences kept() {
        return context.getSharedPreferences("stand-in", Context.MODE_PRIVATE);
    }

    private List<Purchase> all() {
        List<Purchase> all = new ArrayList<>();
        for (Object one : kept().getAll().values()) {
            all.add(purchase((String) one));
        }
        return all;
    }

    /** One that is paid later is paid by now, if its time has come. */
    private Purchase purchase(String text) {
        try {
            JSONObject said = new JSONObject(text);
            long age = System.currentTimeMillis() - said.getLong("purchaseTime");
            if (said.getInt("purchaseState") == 4 && age >= LATER_MS) {
                said.put("purchaseState", 0);
            }
            Signature signs = Signature.getInstance("SHA1withRSA");
            signs.initSign(key);
            signs.update(said.toString().getBytes("UTF-8"));
            return new Purchase(said, Base64.encodeToString(signs.sign(), Base64.NO_WRAP));
        } catch (IOException | GeneralSecurityException | JSONException error) {
            throw new IllegalStateException(error);
        }
    }

    private Purchase keep(BillingFlowParams sale, int state) {
        String token = "stand-in." + UUID.randomUUID();
        try {
            JSONObject said = new JSONObject();
            said.put("orderId", "STAND-IN");
            said.put("packageName", context.getPackageName());
            said.put("productId", sale.product);
            said.put("purchaseTime", System.currentTimeMillis());
            said.put("purchaseState", state);
            said.put("purchaseToken", token);
            said.put("obfuscatedAccountId", sale.account);
            said.put("obfuscatedProfileId", sale.order);
            said.put("quantity", 1);
            kept().edit().putString(token, said.toString()).commit();
            return purchase(said.toString());
        } catch (JSONException error) {
            throw new IllegalStateException(error);
        }
    }

    private boolean owns(String product) {
        for (Purchase one : all()) {
            if (one.getOriginalJson().contains("\"" + product + "\"")) {
                return true;
            }
        }
        return false;
    }

    private void updated(int code, Purchase purchase) {
        List<Purchase> purchases = purchase == null ? null : List.of(purchase);
        listener.onPurchasesUpdated(BillingResult.of(code), purchases);
    }

    public BillingResult launchBillingFlow(Activity activity, BillingFlowParams sale) {
        if (owns(sale.product)) {
            updated(BillingResponseCode.ITEM_ALREADY_OWNED, null);
            return BillingResult.of(BillingResponseCode.ITEM_ALREADY_OWNED);
        }
        String[] ways = {
            "Pay", "Pay, and the app ends", "Pay later", "Pay, and say it was closed", "Fail"
        };
        new AlertDialog.Builder(activity)
                .setTitle("Stand-in for the store: " + sale.product)
                .setItems(ways, (dialog, way) -> go(sale, way))
                .setNegativeButton(
                        "Close", (dialog, way) -> updated(BillingResponseCode.USER_CANCELED, null))
                .setCancelable(false)
                .show();
        return ok();
    }

    private void go(BillingFlowParams sale, int way) {
        switch (way) {
            case 0 -> updated(BillingResponseCode.OK, keep(sale, 0));
            case 1 -> {
                keep(sale, 0);
                Process.killProcess(Process.myPid());
            }
            case 2 -> {
                Purchase pending = keep(sale, 4);
                updated(BillingResponseCode.OK, pending);
                String token = pending.getPurchaseToken();
                main.postDelayed(
                        () -> {
                            String text = kept().getString(token, null);
                            if (text != null) {
                                updated(BillingResponseCode.OK, purchase(text));
                            }
                        },
                        LATER_MS);
            }
            case 3 -> {
                keep(sale, 0);
                updated(BillingResponseCode.USER_CANCELED, null);
            }
            default -> updated(BillingResponseCode.ERROR, null);
        }
    }

    public void queryPurchasesAsync(
            QueryPurchasesParams params, PurchasesResponseListener listener) {
        boolean isOnce = params.type.equals(ProductType.INAPP);
        answer(() -> listener.onQueryPurchasesResponse(ok(), isOnce ? all() : List.of()));
    }

    public void consumeAsync(ConsumeParams params, ConsumeResponseListener listener) {
        answer(
                () -> {
                    boolean has = kept().contains(params.token);
                    kept().edit().remove(params.token).commit();
                    int code = has ? BillingResponseCode.OK : BillingResponseCode.ITEM_NOT_OWNED;
                    listener.onConsumeResponse(BillingResult.of(code), params.token);
                });
    }
}
