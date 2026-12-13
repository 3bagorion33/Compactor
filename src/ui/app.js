/* jshint strict: true, esversion: 5, browser: true */

var Util = (function() {
	"use strict";

	var powers = '_KMGTPEZY';
	var monotime = function() { return Date.now(); };

	if (window.performance && window.performance.now)
		monotime = function() { return window.performance.now(); };

	return {
		debounce: function(callback, delay) {
			var timeout;
			var fn = function() {
				var context = this;
				var args = arguments;

				clearTimeout(timeout);
				timeout = setTimeout(function() {
					timeout = null;
					callback.apply(context, args);
				}, delay);
			};
			fn.clear = function() {
				clearTimeout(timeout);
				timeout = null;
			};

			return fn;
		},

		throttle: function(callback, delay) {
			var timeout;
			var last;
			var fn = function() {
				var context = this;
				var args = arguments;
				var now = monotime();

				if (last && now < last + delay) {
					clearTimeout(timeout);
					timeout = setTimeout(function() {
						timeout = null;
						last = now;
						callback.apply(context, args);
					}, delay);
				} else {
					last = now;
					callback.apply(context, args);
				}
			};
			fn.clear = function() {
				clearTimeout(timeout);
				timeout = null;
			};

			return fn;
		},

		format_number: function(number, digits) {
			if (digits === undefined) digits = 2;
			return number.toLocaleString("en", {minimumFractionDigits: digits, maximumFractionDigits: digits});
		},

		bytes_to_human_dec: function(bytes) {
			for (var i = powers.length - 1; i > 0; i--) {
				var div = Math.pow(10, 3 * i);
				if (bytes >= div) {
					return Util.format_number(bytes / div, 2) + " " + powers[i] + 'B';
				}
			}

			return Util.format_number(bytes, 0) + ' B';
		},

		bytes_to_human_bin: function(bytes) {
			for (var i = powers.length - 1; i > 0; i--) {
				var div = Math.pow(2, 10*i);
				if (bytes >= div) {
					return Util.format_number(bytes / div, 2) + " " + powers[i] + 'iB';
				}
			}

			return Util.format_number(bytes, 0) + ' B';
		},

		human_to_bytes: function(human) {
			if (!human) return null;
			var num = parseFloat(human);

			var match = (/\s*([KMGTPEZY])(i)?([Bb])?\s*$/i).exec(human);
			if (match) {
				var pow = (match[2] == 'i') ? 1024 : 1000;
				// var mul = (match[3] == 'B') ? 8 : 1;

				num *= Math.pow(pow, powers.indexOf(match[1].toUpperCase()));
			}

			return num;
		},

		number_to_human: function(num) {
			for (var i = powers.length - 1; i > 0; i--) {
				var div = Math.pow(10, 3*i);
				if (num >= div) {
					return Util.format_number(num / div, 2) + powers[i];
				}
			}

			return num;
		},

		human_to_number: function(human) {
			if (!human) return null;
			var num = parseFloat(human);

			var match = (/\s*([KMGTPEZY])\s*$/i).exec(human);

			if (match) {
				num *= Math.pow(1000, powers.indexOf(match[1].toUpperCase()));
			}

			return num;
		},

		sformat: function() {
			var args = arguments;
			return args[0].replace(/\{(\d+)\}/g, function (m, n) { return args[parseInt(n, 10) + 1]; });
		},

		range: function(a, b, step) {
			if (!step) step = 1;
			var arr = [];
			for (var i = a; i < b; i += step) {
				arr.push(i);
			}
			return arr;
		}
	};
})();

Util.bytes_to_human = Util.bytes_to_human_bin;

// Actions call back into Rust
var Action = (function() {
	"use strict";

	return {
		open_url: function(url) {
			external.invoke(JSON.stringify({ type: 'OpenUrl', url: url }));
		},

		reset_config: function() {
			external.invoke(JSON.stringify({ type: 'ResetConfig' }));
		},

		save_config: function(config) {
			config.type = 'SaveConfig';
			external.invoke(JSON.stringify(config));
		},

		exclusions_query: function(query) {
			external.invoke(JSON.stringify({ type: 'ExclusionsQuery', query: query }));
		},

		exclusions_remove: function(paths, query) {
			external.invoke(JSON.stringify({ type: 'ExclusionsRemove', paths: paths, query: query }));
		},

		exclusions_remove_matching: function(query) {
			external.invoke(JSON.stringify({ type: 'ExclusionsRemoveMatching', query: query }));
		},

		exclusions_prune: function(query) {
			external.invoke(JSON.stringify({ type: 'ExclusionsPrune', query: query }));
		},

		exclusions_clear: function(query) {
			external.invoke(JSON.stringify({ type: 'ExclusionsClear', query: query }));
		},

		log_query: function(level, group, query) {
			external.invoke(JSON.stringify({ type: 'LogQuery', level: level, group: group, query: query }));
		},

		history_list: function() {
			external.invoke(JSON.stringify({ type: 'HistoryList' }));
		},

		history_rollback: function(id) {
			external.invoke(JSON.stringify({ type: 'HistoryRollback', id: id }));
		},

		history_delete: function(id) {
			external.invoke(JSON.stringify({ type: 'HistoryDelete', id: id }));
		},

		log_clear: function() {
			external.invoke(JSON.stringify({ type: 'LogClear' }));
		},

		log_open_file: function() {
			external.invoke(JSON.stringify({ type: 'LogOpenFile' }));
		},

		choose_folder: function() {
			external.invoke(JSON.stringify({ type: 'ChooseFolder' }));
		},

		compress: function() {
			external.invoke(JSON.stringify({ type: 'Compress' }));
		},

		decompress: function() {
			external.invoke(JSON.stringify({ type: 'Decompress' }));
		},

		pause: function() {
			external.invoke(JSON.stringify({ type: 'Pause' }));
		},

		resume: function() {
			external.invoke(JSON.stringify({ type: 'Resume' }));
		},

		analyse: function() {
			external.invoke(JSON.stringify({ type: 'Analyse' }));
		},

		stop: function() {
			external.invoke(JSON.stringify({ type: 'Stop' }));
		},

		quit: function() {
			external.invoke(JSON.stringify({ type: 'Quit' }));
		}
	};
})();

// Responses come from Rust
var Response = (function() {
	"use strict";

	return {
		dispatch: function(msg) {
			switch(msg.type) {
				case "Config":
					Gui.set_decimal(msg.decimal);
					Gui.set_compression(msg.compression);
					Gui.set_excludes(msg.excludes);
					Gui.set_extended_config(msg);
					break;

				case "Exclusions":
					Gui.set_exclusions(msg);
					break;

				case "Log":
					Gui.set_log(msg);
					break;

				case "History":
					Gui.set_history(msg.sessions);
					break;

				case "Folder":
					Gui.set_folder(msg.path);
					break;

				case "Version":
					Gui.version(msg.date, msg.version);
					break;

				case "Status":
					Gui.set_status(msg.status, msg.pct);
					break;

				case "Paused":
				case "Resumed":
				case "Stopped":
				case "Scanned":
				case "Compacting":
					Gui[msg.type.toLowerCase()]();
					break;

				case "FolderSummary":
					Gui.set_folder_summary(msg.info);
					break;
			}
		}
	};
})();

// Anything poking the GUI lives here
var Gui = (function() {
	"use strict";

	var exclusion_items = [];
	var exclusion_selected = {};
	var log_group = null;
	var exclusion_reasons = [];
	var SKIP_KEYS = ["pattern", "size", "cloud", "attributes", "estimate", "not_beneficial", "no_gain", "unknown", "error"];
	var REASON_LABELS = {
		estimate: "estimate",
		not_beneficial: "not beneficial",
		no_gain: "no reduction",
		unknown: "not recorded"
	};

	var num = function(sel, def) {
		var v = parseFloat($(sel).val());
		return isNaN(v) ? def : v;
	};

	return {
		boot: function() {
			$("a[href]").on("click", function(e) {
				e.preventDefault();
				Action.open_url($(this).attr("href"));
				return false;
			});

			$("#Button_Save").on("click", function() {
				Action.save_config({
					decimal: $("#SI_Units").val() == "D",
					compression: $("#Compression_Mode").val(),
					excludes: $("#Excludes").val(),
					includes: $("#Includes").val(),
					threads: Math.max(0, Math.min(64, Math.round(num("#Threads", 0)))),
					ratio_threshold: Math.max(0.05, Math.min(1, num("#Ratio_Threshold", 0.95))),
					min_size: Math.max(0, Math.round(num("#Min_Size", 4) * 1024)),
					max_size: Math.max(0, Math.round(num("#Max_Size", 0) * 1024 * 1024)),
					compress_readonly: !!document.getElementById("Compress_Readonly").checked,
					compress_system: !!document.getElementById("Compress_System").checked,
					compress_temporary: !!document.getElementById("Compress_Temporary").checked,
					recompress_lznt1: !!document.getElementById("Recompress_Lznt1").checked
				});
			});

			var search = Util.debounce(function() {
				Action.exclusions_query(Gui.exclusions_query());
			}, 150);
			$("#Exclusions_Search").on("input", search);
			$("#Exclusions_Search").on("keyup", search);

			var log_search = Util.debounce(Gui.log_query, 200);
			$("#Log_Search").on("input", log_search);
			$("#Log_Search").on("keyup", log_search);
			$("#Log_Level").on("change", function() { log_group = null; Gui.log_query(); });

			// Keep the Logs page and the error badge fresh.
			setInterval(Gui.log_query, 3000);

			$("#Button_Reset").on("click", function() {
				Action.reset_config();
			});
		},

		page: function(page) {
			$("nav button").removeClass("active");
			$("#Button_Page_" + page).addClass("active");
			$("section.page").hide();
			$("#" + page).show();

			if (page == "Exclusions") {
				Action.exclusions_query(Gui.exclusions_query());
			}
			if (page == "Logs") {
				Gui.log_query();
			}
			if (page == "History") {
				Action.history_list();
			}
		},

		exclusions_query: function() {
			return $("#Exclusions_Search").val() || "";
		},

		exclusions_remove_selected: function() {
			var paths = [];
			for (var k in exclusion_selected) {
				if (Object.prototype.hasOwnProperty.call(exclusion_selected, k)) {
					paths.push(k);
				}
			}
			if (paths.length > 0) {
				Action.exclusions_remove(paths, Gui.exclusions_query());
			}
		},

		set_exclusions: function(msg) {
			exclusion_reasons = [];
			exclusion_items = [];
			for (var x = 0; x < msg.items.length; x++) {
				exclusion_items.push(msg.items[x][0]);
				exclusion_reasons.push(msg.items[x][1]);
			}
			var still = {};
			var nsel = 0;
			for (var i = 0; i < exclusion_items.length; i++) {
				if (exclusion_selected[exclusion_items[i]]) {
					still[exclusion_items[i]] = true;
					nsel++;
				}
			}
			exclusion_selected = still;

			var info = Util.format_number(msg.total, 0) + " remembered incompressible files";
			if (Gui.exclusions_query() !== "") {
				info += ", " + Util.format_number(msg.matched, 0) + " found";
			}
			if (msg.matched > msg.items.length) {
				info += " (showing first " + Util.format_number(msg.items.length, 0) + ")";
			}
			if (msg.legacy > 0) {
				info += ". Plus " + Util.format_number(msg.legacy, 0) + " hashed entries from older versions: they move into this list when their folder is scanned (Analyse), Clear all removes them too";
			}
			if (msg.message) {
				info = msg.message + ". " + info;
			}
			$("#Exclusions_Info").text(info + ". Click rows to select them.");

			var list = document.getElementById("Exclusions_List");
			while (list.firstChild) list.removeChild(list.firstChild);

			if (exclusion_items.length === 0) {
				var empty = document.createElement("div");
				empty.className = "empty";
				empty.appendChild(document.createTextNode(msg.total === 0 ? "The list is empty" : "Nothing found"));
				list.appendChild(empty);
			}

			var frag = document.createDocumentFragment();
			for (var j = 0; j < exclusion_items.length; j++) {
				var row = document.createElement("div");
				row.className = exclusion_selected[exclusion_items[j]] ? "row selected" : "row";
				row.setAttribute("data-idx", "" + j);
				row.title = exclusion_items[j];
				var rs = document.createElement("span");
				rs.className = "reason";
				rs.appendChild(document.createTextNode(REASON_LABELS[exclusion_reasons[j]] || exclusion_reasons[j]));
				row.appendChild(rs);
				row.appendChild(document.createTextNode(exclusion_items[j]));
				row.onclick = Gui.toggle_exclusion_row;
				frag.appendChild(row);
			}
			list.appendChild(frag);
			Gui.update_selected_count(nsel);
		},

		toggle_exclusion_row: function() {
			var path = exclusion_items[parseInt(this.getAttribute("data-idx"), 10)];
			if (exclusion_selected[path]) {
				delete exclusion_selected[path];
				this.className = "row";
			} else {
				exclusion_selected[path] = true;
				this.className = "row selected";
			}
			var n = 0;
			for (var k in exclusion_selected) {
				if (Object.prototype.hasOwnProperty.call(exclusion_selected, k)) n++;
			}
			Gui.update_selected_count(n);
		},

		update_selected_count: function(n) {
			$("#Button_Excl_Remove_Selected").text("✖ Remove selected (" + n + ")");
		},

		set_extended_config: function(msg) {
			$("#Includes").val(msg.includes);
			$("#Threads").val(msg.threads);
			$("#Cpu_Count").text(msg.cpus);
			$("#Ratio_Threshold").val(Util.format_number(msg.ratio_threshold, 2));
			$("#Min_Size").val(Math.round(msg.min_size / 1024 * 100) / 100);
			$("#Max_Size").val(Math.round(msg.max_size / 1024 / 1024 * 100) / 100);
			document.getElementById("Compress_Readonly").checked = !!msg.compress_readonly;
			document.getElementById("Compress_System").checked = !!msg.compress_system;
			document.getElementById("Compress_Temporary").checked = !!msg.compress_temporary;
			document.getElementById("Recompress_Lznt1").checked = !!msg.recompress_lznt1;
		},

		version: function(date, version) {
			$(".compile-date").text(date);
			$(".version").text(version);
		},

		set_decimal: function(dec) {
			var field = $("#SI_Units");
			if (dec) {
				field.val("D");
				Util.bytes_to_human = Util.bytes_to_human_dec;
			} else {
				field.val("I");
				Util.bytes_to_human = Util.bytes_to_human_bin;
			}
		},

		set_compression: function(compression) {
			$("#Compression_Mode").val(compression);
		},

		set_excludes: function(excludes) {
			$("#Excludes").val(excludes);
		},

		set_folder: function(folder) {
			var bits = folder.split(/:\\|\\/).map(function(x) { return document.createTextNode(x); });
			var end = bits.pop();

			var button = $("#Button_Folder");
			button.empty();
			bits.forEach(function(bit) {
				button.append(bit);
				button.append($("<span>❱</span>"));
			});
			button.append(end);

			Gui.scanning();
		},

		set_status: function(status, pct) {
			$("#Activity_Text").text(status);
			if (pct != null) {
				$("#Activity_Progress").val(pct);
			} else {
				$("#Activity_Progress").removeAttr("value");
			}
		},

		scanning: function() {
			Gui.reset_folder_summary();
			$("#Activity").show();
			$("#Analysis").show();
			$("#Button_Pause").show();
			$("#Button_Resume").hide();
			$("#Button_Stop").show();
			$("#Button_Analyse").hide();
			$("#Button_Compress").hide();
			$("#Button_Decompress").hide();
			$("#Command").show();
		},

		compacting: function() {
			$("#Button_Pause").show();
			$("#Button_Resume").hide();
			$("#Button_Stop").show();
			$("#Button_Analyse").hide();
			$("#Button_Compress").hide();
			$("#Button_Decompress").hide();
		},

		paused: function() {
			$("#Button_Pause").hide();
			$("#Button_Resume").show();
		},

		resumed: function() {
			$("#Button_Pause").show();
			$("#Button_Resume").hide();
		},

		stopped: function() {
			Gui.scanned();
		},

		scanned: function() {
			$("#Button_Pause").hide();
			$("#Button_Resume").hide();
			$("#Button_Stop").hide();
			$("#Button_Analyse").show();

			if ($("#File_Count_Compressible").text() != "0") {
				$("#Button_Compress").show();
			} else {
				$("#Button_Compress").hide();
			}

			if ($("#File_Count_Compressed").text() != "0") {
				$("#Button_Decompress").show();
			} else {
				$("#Button_Decompress").hide();
			}
		},

		reset_folder_summary: function() {
			Gui.set_folder_summary({
				logical_size: 0,
				physical_size: 0,
				compressed: {count: 0, logical_size: 0, physical_size: 0},
				compressible: {count: 0, logical_size: 0, physical_size: 0},
				skipped: {count: 0, logical_size: 0, physical_size: 0},
				skip_reasons: null
			});
		},

		set_folder_summary: function(data) {
			$("#Size_Logical").text(Util.bytes_to_human(data.logical_size));
			$("#Size_Physical").text(Util.bytes_to_human(data.physical_size));

			if (data.logical_size > 0) {
				var ratio = (data.physical_size / data.logical_size);
				$("#Compress_Ratio").text(Util.format_number(ratio, 2));
			} else {
				$("#Compress_Ratio").text("1.00");
			}

			var total = data.logical_size;
			var pct = function(size) {
				return total > 0 ? "" + 100 * (size / total).toFixed(4) + "%" : "0";
			};

			$("#Compressed_Size").text(Util.bytes_to_human(data.compressed.physical_size));
			$("#Compressible_Size").text(Util.bytes_to_human(data.compressible.physical_size));
			document.getElementById("Breakdown_Compressed").style.width = pct(data.compressed.physical_size);
			document.getElementById("Breakdown_Compressible").style.width = pct(data.compressible.physical_size);

			$("#Space_Saved").text(Util.bytes_to_human(data.compressed.logical_size - data.compressed.physical_size));

			$("#File_Count_Compressed").text(Util.format_number(data.compressed.count, 0));
			$("#File_Count_Compressible").text(Util.format_number(data.compressible.count, 0));

			var r = data.skip_reasons;
			var n = function(x) { return Util.format_number(x, 0); };
			for (var i = 0; i < SKIP_KEYS.length; i++) {
				var key = SKIP_KEYS[i];
				var t = r ? r[key] : null;
				var row = document.getElementById("Row_" + key);
				var seg = document.getElementById("Seg_" + key);
				if (!t || t.count === 0) {
					row.style.display = "none";
					seg.style.width = "0";
					continue;
				}
				row.style.display = "";
				$(row).find(".size").text(Util.bytes_to_human(t.physical_size));
				$(row).find(".count").text(n(t.count));
				seg.style.width = pct(t.physical_size);

				var detail = [];
				if (key == "size" && r.empty) detail.push(n(r.empty) + " empty");
				if (key == "attributes") {
					if (r.system) detail.push("system " + n(r.system));
					if (r.readonly) detail.push("read-only " + n(r.readonly));
					if (r.temporary) detail.push("temporary " + n(r.temporary));
					if (r.lznt1) detail.push("LZNT1 " + n(r.lznt1));
				}
				$(row).find(".detail").text(detail.length ? "(" + detail.join(", ") + ")" : "");
			}
		},

		// ---- History page ----

		set_history: function(sessions) {
			var list = document.getElementById("History_List");
			while (list.firstChild) list.removeChild(list.firstChild);

			if (sessions.length === 0) {
				var empty = document.createElement("div");
				empty.className = "empty";
				empty.appendChild(document.createTextNode("No compression sessions recorded yet"));
				list.appendChild(empty);
				return;
			}

			var div = function(cls, text) {
				var d = document.createElement("div");
				d.className = cls;
				d.appendChild(document.createTextNode(text));
				return d;
			};

			for (var i = 0; i < sessions.length; i++) {
				var s = sessions[i];
				var box = document.createElement("div");
				box.className = "session";

				var title = s.started + (s.finished ? " – " + s.finished.split(" ")[1] : " (interrupted)") + "  ·  " + s.compression;
				box.appendChild(div("title", title));
				box.appendChild(div("folder", s.folder));
				box.appendChild(div("stats", Util.format_number(s.files, 0) + " files compressed, " + Util.bytes_to_human(s.saved) + " saved"));
				if (s.rolled_back) {
					box.appendChild(div("rolled", "Rolled back " + s.rolled_back));
				}

				var rb = document.createElement("button");
				rb.className = "decompress";
				rb.appendChild(document.createTextNode(s.rolled_back ? "↶ Roll back again" : "↶ Roll back"));
				rb.setAttribute("data-id", s.id);
				rb.onclick = function() {
					Gui.page("Compress");
					Action.history_rollback(this.getAttribute("data-id"));
				};
				box.appendChild(rb);

				var del = document.createElement("button");
				del.className = "stop";
				del.appendChild(document.createTextNode("✖ Delete entry"));
				del.setAttribute("data-id", s.id);
				del.onclick = function() {
					Action.history_delete(this.getAttribute("data-id"));
				};
				box.appendChild(del);

				list.appendChild(box);
			}
		},

		// ---- Logs page ----

		log_query: function() {
			Action.log_query($("#Log_Level").val(), log_group, $("#Log_Search").val() || "");
		},

		log_refresh: function() {
			Gui.log_query();
		},

		set_log: function(msg) {
			var log = msg.log;
			var badge = log.errors > 0 ? "(" + Util.format_number(log.errors, 0) + ")" : "";
			$("#Log_Badge").text(badge);

			if (document.getElementById("Logs").style.display == "none") return;

			$("#Log_Info").text(
				Util.format_number(log.total, 0) + " entries in this session: " +
				Util.format_number(log.errors, 0) + " errors, " +
				Util.format_number(log.warnings, 0) + " warnings. " +
				(log.matched > log.items.length ? "Showing the newest " + Util.format_number(log.items.length, 0) + " of " + Util.format_number(log.matched, 0) + " matching. " : "") +
				(log.file ? "Full log: " + log.file : "")
			);

			// Groups
			var groups = document.getElementById("Log_Groups");
			while (groups.firstChild) groups.removeChild(groups.firstChild);
			if (log.groups.length === 0) {
				var none = document.createElement("div");
				none.className = "empty";
				none.appendChild(document.createTextNode("Nothing here"));
				groups.appendChild(none);
			}
			for (var g = 0; g < log.groups.length; g++) {
				var grp = log.groups[g];
				var gd = document.createElement("div");
				gd.className = (log_group === grp.message) ? "group selected" : "group";
				gd.setAttribute("data-msg", grp.message);
				gd.onclick = Gui.log_group_click;

				var cnt = document.createElement("span");
				cnt.className = "count";
				cnt.appendChild(document.createTextNode(Util.format_number(grp.count, 0)));
				gd.appendChild(cnt);
				gd.appendChild(Gui.level_badge(grp.level));
				gd.appendChild(document.createTextNode(grp.message));
				groups.appendChild(gd);
			}

			// Filter indicator
			var filt = $("#Log_Filter");
			filt.empty();
			if (log_group !== null) {
				var a = document.createElement("a");
				a.appendChild(document.createTextNode("(only: " + log_group + " ✖)"));
				a.onclick = function() { log_group = null; Gui.log_query(); };
				filt.append(a);
			}

			// Entries
			var list = document.getElementById("Log_List");
			while (list.firstChild) list.removeChild(list.firstChild);
			if (log.items.length === 0) {
				var empty = document.createElement("div");
				empty.className = "empty";
				empty.appendChild(document.createTextNode("No entries"));
				list.appendChild(empty);
			}
			var frag = document.createDocumentFragment();
			for (var i = 0; i < log.items.length; i++) {
				var e = log.items[i];
				var d = document.createElement("div");
				d.className = "entry";
				d.appendChild(Gui.level_badge(e.level));
				var meta = document.createElement("span");
				meta.className = "meta";
				meta.appendChild(document.createTextNode(e.time + " " + e.op));
				d.appendChild(meta);
				d.appendChild(document.createTextNode(e.message));
				if (e.path) {
					var p = document.createElement("div");
					p.className = "path";
					p.appendChild(document.createTextNode(e.path));
					d.appendChild(p);
				}
				frag.appendChild(d);
			}
			list.appendChild(frag);
		},

		level_badge: function(level) {
			var b = document.createElement("span");
			b.className = "lvl " + level;
			b.appendChild(document.createTextNode(level));
			return b;
		},

		log_group_click: function() {
			var m = this.getAttribute("data-msg");
			log_group = (log_group === m) ? null : m;
			Gui.log_query();
		},

		analysis_complete: function() {
			$("#Activity").hide();
			$("#Analysis").show();

		}
	};
})();

$(document).ready(Gui.boot);
