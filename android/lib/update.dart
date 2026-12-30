/// Newer versions of this app: looked for on GitHub, installed when the owner taps. The other side is `Updates.kt`.
library;

import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';

import 'store.dart';

/// Where the app is published (`tools/phone-publish.ps1`).
const _releases = 'https://api.github.com/repos/ProhibitionWay/claude-hud-phone/releases/latest';
const _files = 'https://github.com/ProhibitionWay/claude-hud-phone/releases/download/';

/// A published app is some 36 MB. More than this is not one.
const _largest = 200 * 1000 * 1000;

const thisVersion = String.fromEnvironment('VERSION', defaultValue: 'test');

class Release {
  const Release(this.version, this.url, this.size, this.sha256);
  final String version, url, sha256;
  final int size;

  /// From what GitHub says of its newest release. Null: it has no app that may be installed.
  static Release? read(Object? from) {
    if (from is! Map) return null;
    final tag = from['tag_name'], assets = from['assets'];
    if (tag is! String || !tag.startsWith('v') || numbers(tag.substring(1)) == null || assets is! List) return null;
    for (final a in assets.whereType<Map>()) {
      final url = a['browser_download_url'], size = a['size'], digest = a['digest'];
      if (a['name'] != 'claude-hud-phone-$tag.apk') continue;
      if (url is! String || !url.startsWith(_files) || url.contains('..')) return null;
      if (size is! int || size <= 0 || size > _largest) return null;
      if (digest is! String || !RegExp(r'^sha256:[0-9a-f]{64}$').hasMatch(digest)) return null;
      return Release(tag.substring(1), url, size, digest.substring(7));
    }
    return null;
  }

  static List<int>? numbers(String version) =>
      RegExp(r'^\d{1,6}(\.\d{1,6}){2}$').hasMatch(version) ? [for (final n in version.split('.')) int.parse(n)] : null;

  /// False also if one of the two is no version, as that of a build for tries.
  static bool newer(String than, String have) {
    final a = numbers(than), b = numbers(have);
    if (a == null || b == null) return false;
    for (var i = 0; i < 3; i++) {
      if (a[i] != b[i]) return a[i] > b[i];
    }
    return false;
  }
}

/// The internet and Android, as far as an update needs them.
abstract class Outside {
  /// What the newest release says, as GitHub sends it.
  Future<Object?> newest();

  /// Into a file of this app. `got`: how many bytes are there.
  Future<String> load(Release what, void Function(int) got);

  /// Null: Android asks the owner now. Else what is in the way.
  Future<String?> install(String file, String sha256);
}

class RealOutside implements Outside {
  static const _android = MethodChannel('claude_hud/update');

  Future<HttpClientResponse> _get(HttpClient client, Uri from) async {
    final request = await client.getUrl(from);
    // GitHub wants a name. It says nothing about the owner or the phone.
    request.headers.set(HttpHeaders.userAgentHeader, 'claude-hud-phone');
    final answer = await request.close();
    if (answer.statusCode != 200) throw HttpException('GitHub answers ${answer.statusCode}');
    return answer;
  }

  HttpClient _client() => HttpClient()..connectionTimeout = const Duration(seconds: 15);

  @override
  Future<Object?> newest() async {
    final client = _client();
    try {
      final answer = await _get(client, Uri.parse(_releases));
      return jsonDecode(await answer.transform(utf8.decoder).join().timeout(const Duration(seconds: 30)));
    } finally {
      client.close(force: true);
    }
  }

  @override
  Future<String> load(Release what, void Function(int) got) async {
    final client = _client();
    final file = File('${Directory.systemTemp.path}/update.apk');
    final into = file.openWrite();
    try {
      final answer = await _get(client, Uri.parse(what.url));
      var n = 0;
      await for (final part in answer.timeout(const Duration(seconds: 30))) {
        n += part.length;
        if (n > what.size) break;
        into.add(part);
        await into.flush();
        got(n);
      }
      if (n != what.size) throw const HttpException('The download is not complete');
      return file.path;
    } finally {
      await into.close();
      client.close(force: true);
    }
  }

  @override
  Future<String?> install(String file, String sha256) async {
    try {
      return await _android.invokeMethod<String>('install', {'file': file, 'sha256': sha256});
    } on PlatformException catch (e) {
      return e.message ?? 'Android did not install it';
    }
  }
}

/// What Claude on the PC says of a version it has read: the one file that may be installed.
class Checked {
  const Checked(this.sha256, this.said);
  final String sha256, said;
}

/// Asks the PC to read what has changed from one version to another. Throws what is in the way.
typedef Check = Future<Checked> Function(String from, String to);

class Updates {
  Updates(this.store, {Outside? outside, this.version = thisVersion, this.check})
      : outside = outside ?? RealOutside();
  final Store store;

  /// Without it nothing is installed.
  Check? check;
  final Outside outside;
  final String version;

  /// GitHub is not asked more often.
  static const _again = Duration(hours: 1);

  /// Whether it looks by itself.
  final on = ValueNotifier(true);

  /// A newer one.
  final found = ValueNotifier<Release?>(null);

  /// What happens, or why it did not.
  final says = ValueNotifier<String?>(null);
  final busy = ValueNotifier(false);
  DateTime? _looked;
  bool _read = false;

  Future<void> _load() async {
    if (_read) return;
    _read = true;
    on.value = await store.read('updates') != 'off';
  }

  void lookWith(bool yes) {
    on.value = yes;
    store.write('updates', yes ? null : 'off');
    if (yes) {
      unawaited(look());
    } else {
      found.value = null;
      says.value = null;
    }
  }

  /// `asked`: the owner tapped for it, so it looks now and says what came of it.
  Future<void> look({bool asked = false}) async {
    await _load();
    if (Release.numbers(version) == null || busy.value) return;
    if (!asked) {
      if (!on.value || (_looked != null && DateTime.now().difference(_looked!) < _again)) return;
    }
    _looked = DateTime.now();
    if (asked) says.value = 'Looking…';
    try {
      final newest = Release.read(await outside.newest());
      found.value = newest != null && Release.newer(newest.version, version) ? newest : null;
      if (asked) {
        says.value = newest == null ? 'GitHub has no app to install' : (found.value == null ? 'This is the newest' : null);
      }
    } catch (e) {
      if (asked) says.value = "GitHub can't be reached";
    }
  }

  Future<void> install() async {
    final what = found.value;
    if (what == null || busy.value) return;
    busy.value = true;
    try {
      says.value = 'Claude on the PC is reading what changed. This can take some minutes…';
      final Checked checked;
      try {
        final ask = check;
        if (ask == null) throw 'No PC can check it';
        checked = await ask(version, what.version);
      } catch (why) {
        says.value = 'Not installed. $why';
        return;
      }
      if (checked.sha256 != what.sha256) {
        says.value = 'Not installed. Claude on the PC saw another file than the one offered here';
        return;
      }
      says.value = 'Downloading…';
      final file = await outside.load(what, (n) => says.value = 'Downloading… ${n * 100 ~/ what.size}%');
      says.value = 'Checking the file…';
      // Stands there while Android asks. This ends only if it was not installed, or the app is replaced.
      says.value = 'Claude read it: ${checked.said}';
      final problem = await outside.install(file, checked.sha256);
      if (problem != null) says.value = problem;
    } catch (e) {
      says.value = 'The download did not work. Try again';
    } finally {
      busy.value = false;
    }
  }
}
