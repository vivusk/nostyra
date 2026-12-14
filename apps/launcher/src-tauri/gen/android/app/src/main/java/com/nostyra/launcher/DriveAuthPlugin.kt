package com.nostyra.launcher

import android.accounts.Account
import android.app.Activity
import androidx.activity.result.ActivityResult
import androidx.activity.result.IntentSenderRequest
import app.tauri.annotation.ActivityCallback
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import com.google.android.gms.auth.api.identity.AuthorizationRequest
import com.google.android.gms.auth.api.identity.ClearTokenRequest
import com.google.android.gms.auth.api.identity.Identity
import com.google.android.gms.common.api.Scope

@InvokeArg
class DriveAuthArgs {
    var accountName: String? = null
    var interactive: Boolean = false
}

@InvokeArg
class DriveTokenArgs { lateinit var token: String }

/** The bearer is passed only to the Rust provider, never returned to the web view. */
@TauriPlugin
class DriveAuthPlugin(private val activity: Activity) : Plugin(activity) {
    @Command
    fun clearToken(invoke: Invoke) {
        val token = invoke.parseArgs(DriveTokenArgs::class.java).token
        Identity.getAuthorizationClient(activity)
            .clearToken(ClearTokenRequest.builder().setToken(token).build())
            .addOnSuccessListener { invoke.resolve() }
            .addOnFailureListener { invoke.reject("Cannot refresh Drive authorization") }
    }

    @Command
    fun authorize(invoke: Invoke) {
        val args = invoke.parseArgs(DriveAuthArgs::class.java)
        val request = AuthorizationRequest.builder()
            .setRequestedScopes(listOf(Scope("https://www.googleapis.com/auth/drive.file")))
        if (args.interactive) {
            request.setPrompt(AuthorizationRequest.Prompt.SELECT_ACCOUNT)
        } else {
            val accountName = args.accountName
            if (accountName.isNullOrBlank()) {
                invoke.reject("Drive sign-in required")
                return
            }
            request.setAccount(Account(accountName, "com.google"))
        }
        Identity.getAuthorizationClient(activity).authorize(request.build())
            .addOnSuccessListener { result ->
                if (result.hasResolution()) {
                    if (!args.interactive) {
                        invoke.reject("Drive authorization requires interaction")
                    } else {
                        val sender = result.pendingIntent?.intentSender
                        if (sender == null) invoke.reject("Drive authorization unavailable")
                        else startIntentSenderForResult(invoke, IntentSenderRequest.Builder(sender).build(), "authorizationResult")
                    }
                } else {
                    val token = result.accessToken
                    if (token.isNullOrBlank()) invoke.reject("Drive authorization returned no token")
                    else invoke.resolve(JSObject().put("token", token))
                }
            }
            .addOnFailureListener { invoke.reject("Drive authorization unavailable") }
    }

    @ActivityCallback
    fun authorizationResult(invoke: Invoke, result: ActivityResult) {
        if (result.resultCode != Activity.RESULT_OK) {
            invoke.reject("Drive authorization cancelled")
            return
        }
        try {
            val token = Identity.getAuthorizationClient(activity)
                .getAuthorizationResultFromIntent(result.data).accessToken
            if (token.isNullOrBlank()) invoke.reject("Drive authorization returned no token")
            else invoke.resolve(JSObject().put("token", token))
        } catch (_: Exception) {
            invoke.reject("Drive authorization failed")
        }
    }
}
