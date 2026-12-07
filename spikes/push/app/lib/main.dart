import 'dart:async';

import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay_push_spike/push_service.dart';

void main() {
  WidgetsFlutterBinding.ensureInitialized();
  runApp(PushSpikeApp());
}

class PushSpikeApp extends StatelessWidget {
  PushSpikeApp({
    super.key,
    PushTokenClient? tokenClient,
    SpikeServerClient? serverClient,
  }) : tokenClient = tokenClient ?? DefaultPushTokenClient(),
       serverClient = serverClient ?? HttpSpikeServerClient();

  final PushTokenClient tokenClient;
  final SpikeServerClient serverClient;

  @override
  Widget build(BuildContext context) {
    return MaterialApp(
      title: 'Relay Push Spike',
      theme: ThemeData(useMaterial3: true),
      home: PushSpikeHomePage(
        tokenClient: tokenClient,
        serverClient: serverClient,
      ),
    );
  }
}

class PushSpikeHomePage extends StatefulWidget {
  const PushSpikeHomePage({
    super.key,
    required this.tokenClient,
    required this.serverClient,
  });

  final PushTokenClient tokenClient;
  final SpikeServerClient serverClient;

  @override
  State<PushSpikeHomePage> createState() => _PushSpikeHomePageState();
}

class _PushSpikeHomePageState extends State<PushSpikeHomePage> {
  final TextEditingController _serverController = TextEditingController(
    text: 'http://127.0.0.1:8080',
  );
  StreamSubscription<String>? _noticeSub;

  PushRegistration? _registration;
  String _status = 'Not registered yet';
  String? _serverResponse;
  final List<String> _notices = <String>[];
  bool _busy = false;

  @override
  void initState() {
    super.initState();
    _noticeSub = widget.tokenClient.foregroundNotices.listen((String notice) {
      if (!mounted) {
        return;
      }
      setState(() {
        _notices.insert(0, notice);
      });
    });
  }

  @override
  void dispose() {
    _noticeSub?.cancel();
    _serverController.dispose();
    super.dispose();
  }

  Future<void> _registerForPush() async {
    setState(() {
      _busy = true;
      _status = 'Requesting push token...';
    });
    try {
      final reg = await widget.tokenClient.registerForPush();
      if (!mounted) {
        return;
      }
      setState(() {
        _registration = reg;
        _status = 'Registered on ${reg.platform}';
      });
    } catch (err) {
      if (!mounted) {
        return;
      }
      setState(() {
        _status = 'Push registration failed: $err';
      });
    } finally {
      if (mounted) {
        setState(() {
          _busy = false;
        });
      }
    }
  }

  Future<void> _sendToThrowawayServer() async {
    final reg = _registration;
    if (reg == null) {
      return;
    }
    setState(() {
      _busy = true;
      _serverResponse = 'Posting to throwaway server...';
    });
    try {
      final resp = await widget.serverClient.registerToken(
        serverBaseUrl: _serverController.text,
        registration: reg,
      );
      if (!mounted) {
        return;
      }
      setState(() {
        _serverResponse = resp;
      });
    } catch (err) {
      if (!mounted) {
        return;
      }
      setState(() {
        _serverResponse = 'Server registration failed: $err';
      });
    } finally {
      if (mounted) {
        setState(() {
          _busy = false;
        });
      }
    }
  }

  @override
  Widget build(BuildContext context) {
    final reg = _registration;
    return Scaffold(
      appBar: AppBar(title: const Text('Relay G1 Push Spike')),
      body: Padding(
        padding: const EdgeInsets.all(16),
        child: ListView(
          children: <Widget>[
            Text(_status),
            const SizedBox(height: 12),
            ElevatedButton(
              onPressed: _busy ? null : _registerForPush,
              child: const Text('Register for Push'),
            ),
            if (reg != null) ...<Widget>[
              const SizedBox(height: 16),
              Text('Platform: ${reg.platform}'),
              const SizedBox(height: 8),
              SelectableText('Token: ${reg.token}'),
              const SizedBox(height: 8),
              OutlinedButton(
                onPressed: () {
                  Clipboard.setData(ClipboardData(text: reg.token));
                },
                child: const Text('Copy Token'),
              ),
              const SizedBox(height: 16),
              TextField(
                controller: _serverController,
                decoration: const InputDecoration(
                  labelText: 'Throwaway Server URL',
                  border: OutlineInputBorder(),
                ),
              ),
              const SizedBox(height: 8),
              ElevatedButton(
                onPressed: _busy ? null : _sendToThrowawayServer,
                child: const Text('Register Token with Throwaway Server'),
              ),
            ],
            if (_serverResponse != null) ...<Widget>[
              const SizedBox(height: 12),
              Text('Server response: $_serverResponse'),
            ],
            if (_notices.isNotEmpty) ...<Widget>[
              const SizedBox(height: 16),
              const Text('Foreground notices:'),
              for (final notice in _notices) Text(notice),
            ],
          ],
        ),
      ),
    );
  }
}
