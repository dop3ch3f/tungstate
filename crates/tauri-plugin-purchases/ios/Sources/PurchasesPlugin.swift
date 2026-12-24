import RevenueCat
import SwiftRs
import Tauri
import UIKit
import WebKit

class SetupArgs: Decodable {
  let apiKey: String
  let entitlement: String
  let trialProduct: String
}

/// What the Rust side reads back, field for field.
struct Standing: Encodable {
  let owned: Bool
  let trialStartedMs: UInt64?
  let price: String?
  let cancelled: Bool
}

/// The lifetime purchase and the free trial item, through RevenueCat and
/// StoreKit.
///
/// The trial is Apple's own pattern for a one-time purchase: a free item that
/// unlocks nothing by itself. The store keeps it, so its date survives a
/// reinstall, and the app's Rust counts a day from it.
class PurchasesPlugin: Plugin {
  private var entitlement = ""
  private var trialProduct = ""

  @objc public func configure(_ invoke: Invoke) throws {
    let args = try invoke.parseArgs(SetupArgs.self)
    entitlement = args.entitlement
    trialProduct = args.trialProduct
    if !Purchases.isConfigured {
      Purchases.configure(withAPIKey: args.apiKey)
    }
    invoke.resolve()
  }

  @objc public func status(_ invoke: Invoke) {
    answer(invoke) { try await Purchases.shared.customerInfo() }
  }

  @objc public func startTrial(_ invoke: Invoke) {
    answer(invoke) {
      let id = self.trialProduct
      guard let item = await Purchases.shared.products([id]).first else {
        throw Refusal("The store has no free trial item set up for tungstate yet.")
      }
      let result = try await Purchases.shared.purchase(product: item)
      return result.customerInfo
    }
  }

  @objc public func buy(_ invoke: Invoke) {
    answer(invoke) {
      guard let lifetime = try await Purchases.shared.offerings().current?.lifetime else {
        throw Refusal("The store has no lifetime purchase set up for tungstate yet.")
      }
      let result = try await Purchases.shared.purchase(package: lifetime)
      if result.userCancelled { throw Cancelled() }
      return result.customerInfo
    }
  }

  @objc public func restore(_ invoke: Invoke) {
    answer(invoke) { try await Purchases.shared.restorePurchases() }
  }

  /// Runs `fetch`, then resolves with the person's standing and the price.
  /// Closing the store's sheet is an answer, not a failure.
  private func answer(_ invoke: Invoke, _ fetch: @escaping () async throws -> CustomerInfo) {
    Task {
      var cancelled = false
      var fetched: CustomerInfo?
      do {
        fetched = try await fetch()
      } catch is Cancelled {
        cancelled = true
      } catch let error as ErrorCode where error == .purchaseCancelledError {
        cancelled = true
      } catch let refusal as Refusal {
        invoke.reject(refusal.message)
        return
      } catch {
        invoke.reject(error.localizedDescription)
        return
      }
      if fetched == nil { fetched = try? await Purchases.shared.customerInfo() }
      guard let info = fetched else {
        invoke.reject("The store could not be reached.")
        return
      }
      let price = try? await Purchases.shared.offerings().current?.lifetime?.storeProduct.localizedPriceString
      let trial = info.nonSubscriptions
        .filter { $0.productIdentifier == self.trialProduct }
        .map(\.purchaseDate)
        .min()
      invoke.resolve(Standing(
        owned: info.entitlements[self.entitlement]?.isActive == true,
        trialStartedMs: trial.map { UInt64($0.timeIntervalSince1970 * 1000) },
        price: price,
        cancelled: cancelled
      ))
    }
  }
}

private struct Cancelled: Error {}

private struct Refusal: Error {
  let message: String
  init(_ message: String) { self.message = message }
}

@_cdecl("init_plugin_purchases")
func initPlugin() -> Plugin {
  return PurchasesPlugin()
}
