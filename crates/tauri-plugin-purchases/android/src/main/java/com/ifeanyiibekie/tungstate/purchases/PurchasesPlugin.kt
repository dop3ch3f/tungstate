package com.ifeanyiibekie.tungstate.purchases

import android.app.Activity
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import com.revenuecat.purchases.CustomerInfo
import com.revenuecat.purchases.PurchaseParams
import com.revenuecat.purchases.Purchases
import com.revenuecat.purchases.PurchasesConfiguration
import com.revenuecat.purchases.PurchasesError
import com.revenuecat.purchases.getCustomerInfoWith
import com.revenuecat.purchases.getOfferingsWith
import com.revenuecat.purchases.purchaseWith
import com.revenuecat.purchases.restorePurchasesWith

@InvokeArg
class SetupArgs {
  lateinit var apiKey: String
  lateinit var entitlement: String
  /** iPhone's free trial item; Android keeps its trial in the app instead. */
  var trialProduct: String = ""
}

/**
 * The lifetime purchase, through RevenueCat and Google Play Billing.
 *
 * RevenueCat checks each purchase with Google and keeps its answer on the
 * phone, so `status` still answers offline once it has answered once. Every
 * call resolves on RevenueCat's callback; the Rust side waits on a worker.
 */
@TauriPlugin
class PurchasesPlugin(private val activity: Activity) : Plugin(activity) {
  private var entitlement = ""

  @Command
  fun configure(invoke: Invoke) {
    val args = invoke.parseArgs(SetupArgs::class.java)
    entitlement = args.entitlement
    if (!Purchases.isConfigured) {
      Purchases.configure(PurchasesConfiguration.Builder(activity.applicationContext, args.apiKey).build())
    }
    invoke.resolve()
  }

  @Command
  fun status(invoke: Invoke) {
    Purchases.sharedInstance.getCustomerInfoWith(
      onError = { error -> reject(invoke, error) },
      onSuccess = { info -> answer(invoke, info) },
    )
  }

  /** Android's trial lives in the app, so there is nothing to take here. */
  @Command
  fun startTrial(invoke: Invoke) = status(invoke)

  @Command
  fun buy(invoke: Invoke) {
    Purchases.sharedInstance.getOfferingsWith(
      onError = { error -> reject(invoke, error) },
      onSuccess = { offerings ->
        val lifetime = offerings.current?.lifetime
        if (lifetime == null) {
          invoke.reject("The store has no lifetime purchase set up for tungstate yet.")
        } else {
          Purchases.sharedInstance.purchaseWith(
            PurchaseParams.Builder(activity, lifetime).build(),
            onError = { error, userCancelled ->
              if (userCancelled) status(invoke, cancelled = true) else reject(invoke, error)
            },
            onSuccess = { _, info -> answer(invoke, info) },
          )
        }
      },
    )
  }

  @Command
  fun restore(invoke: Invoke) {
    Purchases.sharedInstance.restorePurchasesWith(
      onError = { error -> reject(invoke, error) },
      onSuccess = { info -> answer(invoke, info) },
    )
  }

  private fun status(invoke: Invoke, cancelled: Boolean) {
    Purchases.sharedInstance.getCustomerInfoWith(
      onError = { error -> reject(invoke, error) },
      onSuccess = { info -> answer(invoke, info, cancelled) },
    )
  }

  /** The person's standing, with the price asked for alongside: the sheet
   *  shows it, and RevenueCat keeps offerings cached, so it is cheap. */
  private fun answer(invoke: Invoke, info: CustomerInfo, cancelled: Boolean = false) {
    val owned = info.entitlements[entitlement]?.isActive == true
    Purchases.sharedInstance.getOfferingsWith(
      onError = { _ -> invoke.resolve(standing(owned, null, cancelled)) },
      onSuccess = { offerings ->
        val price = offerings.current?.lifetime?.product?.price?.formatted
        invoke.resolve(standing(owned, price, cancelled))
      },
    )
  }

  private fun standing(owned: Boolean, price: String?, cancelled: Boolean): JSObject {
    val out = JSObject()
    out.put("owned", owned)
    out.put("price", price)
    out.put("cancelled", cancelled)
    return out
  }

  /** The code's name goes along (`NetworkError`), for the window to word. */
  private fun reject(invoke: Invoke, error: PurchasesError) =
    invoke.reject(error.underlyingErrorMessage ?: error.message, error.code.name)
}
