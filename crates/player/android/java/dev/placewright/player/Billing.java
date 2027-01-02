package dev.placewright.player;

import android.app.Activity;
import android.content.pm.PackageManager;
import android.os.Handler;
import android.os.Looper;
import com.android.billingclient.api.AccountIdentifiers;
import com.android.billingclient.api.BillingClient;
import com.android.billingclient.api.BillingClient.BillingResponseCode;
import com.android.billingclient.api.BillingClient.ProductType;
import com.android.billingclient.api.BillingClientStateListener;
import com.android.billingclient.api.BillingFlowParams;
import com.android.billingclient.api.BillingFlowParams.ProductDetailsParams;
import com.android.billingclient.api.BillingResult;
import com.android.billingclient.api.ConsumeParams;
import com.android.billingclient.api.PendingPurchasesParams;
import com.android.billingclient.api.ProductDetails;
import com.android.billingclient.api.ProductDetails.OneTimePurchaseOfferDetails;
import com.android.billingclient.api.ProductDetails.SubscriptionOfferDetails;
import com.android.billingclient.api.Purchase;
import com.android.billingclient.api.QueryProductDetailsParams;
import com.android.billingclient.api.QueryPurchasesParams;
import java.util.ArrayDeque;
import java.util.Collections;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.function.Consumer;

/**
 * Google's billing library, for crates/player/src/machine/store.rs, which decides everything:
 * this asks the library and passes on what it answers. The game's thread calls what is public,
 * which never waits; all that is done is done on the system's own thread. Nothing here may
 * write a purchase's token, its JSON or its signature to the log, and nothing but {@link
 * #consume} may finish a purchase. A subscription is acknowledged by the game's server alone.
 */
final class Billing {
    private static final String GOOGLE_PLAY = "com.android.vending";

    private static native void heardSetup(int code, String why);

    private static native void heardPrice(String product, int code, String price);

    private static native void heardPurchase(
            String order, String token, String json, String signature);

    private static native void heardEnd(int code, String why);

    private static native void heardAll(int code, boolean isAfter);

    private static native void heardConsumed(String order, int code);

    private final Activity activity;
    private final Handler main = new Handler(Looper.getMainLooper());

    // Of the system's thread alone.
    private BillingClient client;
    private boolean isConnecting;
    // Once it has been connected the library connects again by itself.
    private boolean wasConnected;
    /** What waits for the connection: each is told how that went. */
    private final ArrayDeque<Consumer<BillingResult>> waiting = new ArrayDeque<>();
    /** What was last said of each product a price was given for. */
    private final Map<String, ProductDetails> products = new HashMap<>();
    /** The base plan a product that is a subscription is sold on. */
    private final Map<String, String> plans = new HashMap<>();

    private boolean isInFront;
    /** A sale asked for while the player was away: Google's screen opens as they come back. */
    private Runnable later;

    Billing(Activity activity) {
        this.activity = activity;
    }

    /** Whether Google Play is on this device. */
    public boolean isHere() {
        try {
            return activity.getPackageManager().getApplicationInfo(GOOGLE_PLAY, 0).enabled;
        } catch (PackageManager.NameNotFoundException error) {
            return false;
        }
    }

    /** {@code plan} is the base plan of a subscription, and empty for what is bought once. */
    public void price(String product, String plan) {
        whenConnected(
                result -> {
                    if (!isOk(result)) {
                        heardPrice(product, result.getResponseCode(), null);
                        return;
                    }
                    QueryProductDetailsParams.Product asked =
                            QueryProductDetailsParams.Product.newBuilder()
                                    .setProductId(product)
                                    .setProductType(
                                            plan.isEmpty() ? ProductType.INAPP : ProductType.SUBS)
                                    .build();
                    client.queryProductDetailsAsync(
                            QueryProductDetailsParams.newBuilder()
                                    .setProductList(Collections.singletonList(asked))
                                    .build(),
                            (found, products) ->
                                    main.post(
                                            () ->
                                                    priced(
                                                            product,
                                                            plan,
                                                            found.getResponseCode(),
                                                            products.getProductDetailsList())));
                });
    }

    private void priced(String product, String plan, int code, List<ProductDetails> found) {
        String price = null;
        if (code == BillingResponseCode.OK) {
            for (ProductDetails details : found) {
                SubscriptionOfferDetails monthly = monthly(details, plan);
                if (product.equals(details.getProductId()) && monthly != null) {
                    products.put(product, details);
                    plans.put(product, plan);
                    price =
                            monthly.getPricingPhases()
                                    .getPricingPhaseList()
                                    .get(0)
                                    .getFormattedPrice();
                    continue;
                }
                OneTimePurchaseOfferDetails offer = offer(details);
                if (product.equals(details.getProductId()) && offer != null) {
                    products.put(product, details);
                    price = offer.getFormattedPrice();
                }
            }
        }
        heardPrice(product, code, price);
    }

    /**
     * A subscription's base plan as it is, and not what the developer may offer on it in Play
     * Console: the player was told of one price for every month.
     */
    private static SubscriptionOfferDetails monthly(ProductDetails details, String plan) {
        List<SubscriptionOfferDetails> all = details.getSubscriptionOfferDetails();
        if (all == null || plan == null) {
            return null;
        }
        for (SubscriptionOfferDetails one : all) {
            if (plan.equals(one.getBasePlanId()) && one.getOfferId() == null) {
                return one;
            }
        }
        return null;
    }

    /**
     * What is sold of a product: the cheapest way this player may buy it now, but for renting it
     * and ordering it before it is out.
     */
    private static OneTimePurchaseOfferDetails offer(ProductDetails details) {
        List<OneTimePurchaseOfferDetails> all = details.getOneTimePurchaseOfferDetailsList();
        if (all == null || all.isEmpty()) {
            return details.getOneTimePurchaseOfferDetails();
        }
        OneTimePurchaseOfferDetails best = null;
        for (OneTimePurchaseOfferDetails one : all) {
            boolean isSale = one.getRentalDetails() == null && one.getPreorderDetails() == null;
            if (isSale
                    && (best == null
                            || one.getPriceAmountMicros() < best.getPriceAmountMicros())) {
                best = one;
            }
        }
        return best;
    }

    public void buy(String product, String account, String order) {
        whenConnected(
                result -> {
                    if (!isOk(result)) {
                        ended(result.getResponseCode(), result.getDebugMessage());
                    } else if (isInFront) {
                        open(product, account, order);
                    } else {
                        // The system lets no app that is not seen open a screen.
                        later = () -> open(product, account, order);
                    }
                });
    }

    private void open(String product, String account, String order) {
        ProductDetails details = products.get(product);
        SubscriptionOfferDetails monthly =
                details == null ? null : monthly(details, plans.get(product));
        OneTimePurchaseOfferDetails offer = details == null ? null : offer(details);
        if (offer == null && monthly == null) {
            ended(BillingResponseCode.ITEM_UNAVAILABLE, "it has no price");
            return;
        }
        ProductDetailsParams.Builder sold =
                ProductDetailsParams.newBuilder().setProductDetails(details);
        String token = monthly != null ? monthly.getOfferToken() : offer.getOfferToken();
        if (token != null) {
            sold.setOfferToken(token);
        }
        BillingFlowParams sale =
                BillingFlowParams.newBuilder()
                        .setProductDetailsParamsList(Collections.singletonList(sold.build()))
                        .setObfuscatedAccountId(account)
                        .setObfuscatedProfileId(order)
                        .build();
        BillingResult opened = client.launchBillingFlow(activity, sale);
        if (!isOk(opened)) {
            ended(opened.getResponseCode(), opened.getDebugMessage());
        }
    }

    /** What was bought, and what was paid that was pending, whenever it was begun. */
    private void updated(BillingResult result, List<Purchase> purchases) {
        if (isOk(result) && purchases != null) {
            for (Purchase purchase : purchases) {
                pass(purchase);
            }
        } else {
            ended(result.getResponseCode(), result.getDebugMessage());
        }
    }

    /** A sale ended with no purchase, as far as Google said. It is asked whether that is so. */
    private void ended(int code, String why) {
        heardEnd(code, why);
        look(true);
    }

    private static void pass(Purchase purchase) {
        AccountIdentifiers of = purchase.getAccountIdentifiers();
        String order = of == null ? null : of.getObfuscatedProfileId();
        heardPurchase(
                order,
                purchase.getPurchaseToken(),
                purchase.getOriginalJson(),
                purchase.getSignature());
    }

    /** Asks for every purchase that is not finished, those that are not paid yet too. */
    public void look() {
        look(false);
    }

    private void look(boolean isAfter) {
        whenConnected(
                result -> {
                    if (!isOk(result)) {
                        heardAll(result.getResponseCode(), isAfter);
                        return;
                    }
                    each(
                            ProductType.INAPP,
                            once ->
                                    each(
                                            ProductType.SUBS,
                                            monthly -> {
                                                // An old Google Play has no subscriptions.
                                                boolean isOnce =
                                                        once != BillingResponseCode.OK
                                                                || monthly
                                                                        == BillingResponseCode
                                                                                .FEATURE_NOT_SUPPORTED;
                                                heardAll(isOnce ? once : monthly, isAfter);
                                            }));
                });
    }

    /** Passes on each purchase of a kind that is not finished, and then how that went. */
    private void each(String type, Consumer<Integer> then) {
        client.queryPurchasesAsync(
                QueryPurchasesParams.newBuilder().setProductType(type).build(),
                (found, purchases) ->
                        main.post(
                                () -> {
                                    if (isOk(found)) {
                                        for (Purchase purchase : purchases) {
                                            // A subscription that is acknowledged is the
                                            // server's to ask after for as long as it lasts.
                                            if (type.equals(ProductType.INAPP)
                                                    || !purchase.isAcknowledged()) {
                                                pass(purchase);
                                            }
                                        }
                                    }
                                    then.accept(found.getResponseCode());
                                }));
    }

    /** Finishes a purchase with Google, which the game asks for only where it is played alone. */
    public void consume(String order, String token) {
        whenConnected(
                result -> {
                    if (!isOk(result)) {
                        heardConsumed(order, result.getResponseCode());
                        return;
                    }
                    client.consumeAsync(
                            ConsumeParams.newBuilder().setPurchaseToken(token).build(),
                            (done, consumed) -> heardConsumed(order, done.getResponseCode()));
                });
    }

    /** The player sees the game: what they paid for elsewhere meanwhile is found. */
    void resumed() {
        isInFront = true;
        if (client == null) {
            // The game sells nothing here, or has not begun.
            return;
        }
        if (later != null) {
            Runnable open = later;
            later = null;
            open.run();
        }
        look(false);
    }

    void paused() {
        isInFront = false;
    }

    private static boolean isOk(BillingResult result) {
        return result.getResponseCode() == BillingResponseCode.OK;
    }

    /** Does this on the system's thread once Google Play is connected, or is found not to be. */
    private void whenConnected(Consumer<BillingResult> ask) {
        main.post(
                () -> {
                    if (wasConnected) {
                        ask.accept(
                                BillingResult.newBuilder()
                                        .setResponseCode(BillingResponseCode.OK)
                                        .build());
                        return;
                    }
                    waiting.add(ask);
                    if (!isConnecting) {
                        connect();
                    }
                });
    }

    private void connect() {
        if (client == null) {
            client =
                    BillingClient.newBuilder(activity)
                            .setListener(
                                    (result, purchases) ->
                                            main.post(() -> updated(result, purchases)))
                            .enablePendingPurchases(
                                    PendingPurchasesParams.newBuilder()
                                            .enableOneTimeProducts()
                                            .build())
                            .enableAutoServiceReconnection()
                            .build();
        }
        isConnecting = true;
        client.startConnection(
                new BillingClientStateListener() {
                    @Override
                    public void onBillingSetupFinished(BillingResult result) {
                        main.post(() -> connected(result));
                    }

                    @Override
                    public void onBillingServiceDisconnected() {
                        // Of use only to one that was never connected.
                        main.post(
                                () ->
                                        connected(
                                                BillingResult.newBuilder()
                                                        .setResponseCode(
                                                                BillingResponseCode
                                                                        .SERVICE_DISCONNECTED)
                                                        .setDebugMessage("it went away")
                                                        .build()));
                    }
                });
    }

    private void connected(BillingResult result) {
        // The library tells of each time it connects again, too.
        if (!isConnecting) {
            return;
        }
        isConnecting = false;
        wasConnected = isOk(result);
        heardSetup(result.getResponseCode(), result.getDebugMessage());
        while (!waiting.isEmpty()) {
            waiting.remove().accept(result);
        }
    }
}
