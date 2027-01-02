package com.android.billingclient.api;

import org.json.JSONObject;

public final class Purchase {
    private final JSONObject said;
    private final String json;
    private final String signature;

    Purchase(JSONObject said, String signature) {
        this.said = said;
        this.json = said.toString();
        this.signature = signature;
    }

    public String getPurchaseToken() {
        return said.optString("purchaseToken");
    }

    public boolean isAcknowledged() {
        return false;
    }

    public String getOriginalJson() {
        return json;
    }

    public String getSignature() {
        return signature;
    }

    public AccountIdentifiers getAccountIdentifiers() {
        return new AccountIdentifiers(said.optString("obfuscatedProfileId"));
    }
}
