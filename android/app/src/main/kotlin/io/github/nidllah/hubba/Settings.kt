package io.github.nidllah.hubba

import android.view.Gravity
import android.view.View
import android.widget.LinearLayout
import android.widget.TextView
import org.json.JSONObject

/**
 * The settings: a menu with a page for each part. Only what belongs on a phone. The rest is
 * set on a computer, or is Android's own: the size of the text, notifications, movement.
 */
class SettingsPage(ui: Ui, doing: Doing) : Page(ui, doing, "Settings") {
    override val key = "settings"

    override fun items(state: JSONObject): List<Item> {
        val computers = HubbaService.devices().filter { it.paired }.joinToString { it.name }
        val lines = listOf(
            Line(Icon.APPEARANCE, "Appearance", appearance(), ::AppearancePage),
            Line(Icon.TASKS, "Tasks", "What a card shows", ::TasksSettingsPage),
            Line(Icon.COMPUTER, "Computers", computers.ifEmpty { "None yet" }, ::ComputersPage),
            Line(Icon.PHONE, "This phone", "Name and wifi", ::PhonePage),
            Line(Icon.FROM, "Updates", version(), ::UpdatesPage),
        )
        return listOf(
            Item("menu", lines.map { it.about }) {
                with(ui) { card(*lines.mapIndexed { i, l -> line(l).let { if (i > 0) it.lineAbove() else it } }.toTypedArray()).pad(0) }
            },
        )
    }

    private class Line(val icon: Icon, val name: String, val about: String, val page: (Ui, Doing) -> Page)

    private fun line(l: Line) = with(ui) {
        row(
            icon(l.icon, 24, color.accent),
            column(
                text(l.name, letters = look.name),
                muted(l.about, size.caption).apply {
                    maxLines = 1
                    ellipsize = android.text.TextUtils.TruncateAt.END
                },
            ).stretch(),
            icon(Icon.GO, 18, color.muted),
            gap = 16,
        ).apply { minimumHeight = dp(70) }.pad(16, 10).press { doing.show(l.page(ui, doing)) }.wide()
    }

    private fun appearance() = with(Themes) {
        val name = name(now(ui.context))
        if (follows(ui.context)) "$name, follows the phone" else name
    }

    private fun version(): String {
        val mine = Updates.version(ui.context)
        return when (val now = Updates.state) {
            Updates.State.Newest -> "$mine is the newest"
            is Updates.State.Available -> "${now.version.name} is here"
            is Updates.State.Ready -> "${now.version.name} is downloaded"
            else -> "This is $mine"
        }
    }

    companion object {
        /** One of the settings' pages, by its [Page.key]. */
        fun named(key: String, ui: Ui, doing: Doing): Page? = when (key) {
            "settings" -> SettingsPage(ui, doing)
            "appearance" -> AppearancePage(ui, doing)
            "dark theme" -> ThemePage(ui, doing, dark = true)
            "light theme" -> ThemePage(ui, doing, dark = false)
            "tasks settings" -> TasksSettingsPage(ui, doing)
            "computers" -> ComputersPage(ui, doing)
            "phone" -> PhonePage(ui, doing)
            "updates" -> UpdatesPage(ui, doing)
            else -> null
        }
    }
}

/** A part of the settings, in groups. */
abstract class SettingsPart(ui: Ui, doing: Doing, title: String) : Page(ui, doing, title) {
    /** [title]: only when the page has several. */
    protected fun group(key: String, title: String?, looks: Any?, fill: LinearLayout.() -> Unit) = Item(key, looks) {
        with(ui) {
            val parts = listOfNotNull(title?.let { label(it).margins(start = 4, bottom = 8) }, card().apply(fill))
            column(*parts.toTypedArray()).wide().margins(bottom = 20)
        }
    }

    /** In line with the text above it. */
    protected fun TextView.inCard() = apply {
        gravity = Gravity.START or Gravity.CENTER_VERTICAL
        setPadding(0, ui.dp(10), ui.dp(14), ui.dp(4))
    }
}

class TasksSettingsPage(ui: Ui, doing: Doing) : SettingsPart(ui, doing, "Tasks") {
    override val key = "tasks settings"

    override fun items(state: JSONObject): List<Item> {
        val on = CardNotes.on(ui.context)
        return listOf(
            group("cards", null, on) {
                with(ui) {
                    addView(
                        toggle("Latest note on the cards", on, "The first sentence of a task's newest note.") {
                            CardNotes.set(context, !on)
                            doing.redraw()
                        },
                    )
                }
            },
        )
    }
}

class ComputersPage(ui: Ui, doing: Doing) : SettingsPart(ui, doing, "Computers") {
    override val key = "computers"

    override fun items(state: JSONObject): List<Item> {
        val paired = HubbaService.devices().filter { it.paired }
        return listOf(
            group("computers", null, paired.map { it.name to it.connected }) {
                with(ui) {
                    paired.forEach { d ->
                        addView(
                            row(
                                computer(d), text(d.name).stretch(),
                                button("Unpair", Ui.Tone.QUIET) { askUnpair(d) },
                                gap = 14,
                            ).wide(),
                        )
                    }
                    addView(
                        row(icon(Icon.ADD, 24, color.accent), text("Add a computer", color = color.accent).stretch(), gap = 16)
                            .pad(2, 13).press(corner = look.corner.button) { doing.show(AddPage(ui, doing)) }.wide(),
                    )
                }
            },
        )
    }

    private fun askUnpair(d: Device) = doing.ask(
        cancel = doing::closeQuestion,
        listOf(
            Item("unpair") {
                with(ui) {
                    column(
                        heading("Unpair ${d.name}?"),
                        muted("They can't send anything to each other until you pair them again.")
                            .margins(top = 6, bottom = 18),
                        button("Unpair", Ui.Tone.DANGER) {
                            ask("unpair") { put("device", d.id) }
                            doing.closeQuestion()
                        }.wide(),
                        button("Cancel", Ui.Tone.QUIET, does = doing::closeQuestion).wide().margins(top = 6),
                    ).wide()
                }
            },
        ),
    )
}

class PhonePage(ui: Ui, doing: Doing) : SettingsPart(ui, doing, "This phone") {
    override val key = "phone"

    override fun items(state: JSONObject) = listOf(
        group("phone", "Name", state.optString("name")) {
            with(ui) {
                addView(text(state.optString("name").ifEmpty { "Unknown" }))
                addView(
                    muted("What your computers call it. It is the phone's own name, from Android's settings.")
                        .margins(top = 4),
                )
                addView(
                    muted("hubba rests when you leave it, so it uses no battery then.").margins(top = 10),
                )
            }
        },
        wifi(state.optJSONObject("network")),
    )

    private fun wifi(network: JSONObject?): Item {
        val how = network?.optString("state")
        return group("wifi", "This wifi", network?.optString("id") + how + HubbaService.waking) {
            with(ui) {
                addView(
                    text(
                        when (how) {
                            null -> if (HubbaService.waking) "One moment…" else "Not on wifi"
                            "trusted" -> "You said it is yours"
                            else -> "Only your own computers can see the phone"
                        },
                    ),
                )
                addView(
                    muted(
                        when (how) {
                            null -> "hubba never uses the mobile network."

                            "trusted" -> "Until the phone leaves it, everyone on it can see the phone's name. " +
                                "Only computers you paired can do anything."

                            else -> "Nobody else on this wifi can tell that hubba is here. " +
                                "It asks you first when you add a computer."
                        },
                    ).margins(top = 4),
                )
                if (how == "trusted") {
                    addView(
                        button("Hide from the others", Ui.Tone.QUIET) {
                            ask("trust_network") { put("network", network.getString("id")).put("yes", false) }
                        }.inCard(),
                    )
                }
            }
        }
    }
}

class UpdatesPage(ui: Ui, doing: Doing) : SettingsPart(ui, doing, "Updates") {
    override val key = "updates"

    override fun items(state: JSONObject): List<Item> {
        val now = Updates.state
        val automatic = Updates.automatic(ui.context)
        // (Not how far a download has come: the button at the top of the tabs says that.)
        val looks = listOf(now::class, (now as? Updates.State.Available)?.version?.name, (now as? Updates.State.Failed)?.why, automatic)
        val version = group("version", null, looks) {
            with(ui) {
                addView(text("Version ${Updates.version(context)}"))
                val says = when (now) {
                    Updates.State.Unknown -> null
                    Updates.State.Checking -> "Looking for a new version…"
                    Updates.State.Newest -> "It is the newest one."
                    is Updates.State.Available -> "Version ${now.version.name} is here."
                    is Updates.State.Downloading -> "Downloading ${now.version.name}…"
                    is Updates.State.Ready -> "Version ${now.version.name} is downloaded. hubba closes while it updates."
                    is Updates.State.Installing -> "Updating to ${now.version.name}…"
                    is Updates.State.Refused -> "Version ${now.version.name} was not installed. ${now.why} You still have the one that works."
                    is Updates.State.Failed -> now.why
                }
                val wrong = now is Updates.State.Refused || now is Updates.State.Failed
                says?.let { addView(text(it, size.small, if (wrong) color.warning else color.muted).margins(top = 4)) }
                (now as? Updates.State.Available)?.version?.new?.forEach { addView(muted("• $it").margins(top = 6)) }
                val does = when (now) {
                    is Updates.State.Available -> "Update to ${now.version.name}"
                    is Updates.State.Ready -> "Restart to update"
                    else -> null
                }
                if (does != null) {
                    addView(button(does, Ui.Tone.MAIN, guarded = true) { doing.update() }.wide().margins(top = 14))
                } else if (now !is Updates.State.Checking && now !is Updates.State.Downloading && now !is Updates.State.Installing) {
                    addView(button("Check for updates") { Updates.check(context) }.wide().margins(top = 14))
                }
                addView(
                    toggle("Check for updates automatically", automatic) { Updates.setAutomatic(context, !automatic) }
                        .margins(top = 8),
                )
                addView(button("See all versions", Ui.Tone.QUIET) { doing.openLink(VERSIONS) }.inCard())
            }
        }
        return listOf(version)
    }

    private companion object {
        const val VERSIONS = "https://github.com/Nidllah/hubba/releases?q=hubba+for+Android&expanded=true"
    }
}
