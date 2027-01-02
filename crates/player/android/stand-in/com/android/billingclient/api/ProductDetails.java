package com.android.billingclient.api;

import java.util.Collections;
import java.util.List;

public final class ProductDetails {
    private final String id;

    ProductDetails(String id) {
        this.id = id;
    }

    public String getProductId() {
        return id;
    }

    public OneTimePurchaseOfferDetails getOneTimePurchaseOfferDetails() {
        return new OneTimePurchaseOfferDetails();
    }

    public List<OneTimePurchaseOfferDetails> getOneTimePurchaseOfferDetailsList() {
        return Collections.singletonList(new OneTimePurchaseOfferDetails());
    }

    public List<SubscriptionOfferDetails> getSubscriptionOfferDetails() {
        return null;
    }

    public static final class SubscriptionOfferDetails {
        public String getBasePlanId() {
            return "";
        }

        public String getOfferId() {
            return null;
        }

        public String getOfferToken() {
            return "";
        }

        public PricingPhases getPricingPhases() {
            return new PricingPhases();
        }
    }

    public static final class PricingPhases {
        public List<PricingPhase> getPricingPhaseList() {
            return Collections.emptyList();
        }
    }

    public static final class PricingPhase {
        public String getFormattedPrice() {
            return "";
        }
    }

    public static final class OneTimePurchaseOfferDetails {
        public String getFormattedPrice() {
            return "Nothing (stand-in)";
        }

        public long getPriceAmountMicros() {
            return 0;
        }

        public String getOfferToken() {
            return "offer";
        }

        public Object getRentalDetails() {
            return null;
        }

        public Object getPreorderDetails() {
            return null;
        }
    }
}
