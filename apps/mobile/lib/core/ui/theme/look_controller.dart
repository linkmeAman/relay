import 'package:flutter_riverpod/flutter_riverpod.dart';

import 'relay_look.dart';

final initialLookProvider = Provider<RelayLook>((ref) => RelayLook.fresh);
final saveLookProvider = Provider<Future<void> Function(RelayLook)>(
  (ref) => (_) async {},
);

class LookState {
  const LookState(this.look, {this.failed = false});
  final RelayLook look;
  final bool failed;
}

final lookControllerProvider = NotifierProvider<LookController, LookState>(
  LookController.new,
);

class LookController extends Notifier<LookState> {
  Future<void> _pending = Future.value();
  int _generation = 0;

  @override
  LookState build() => LookState(ref.watch(initialLookProvider));

  void select(RelayLook look) {
    state = LookState(look);
    final generation = ++_generation;
    _pending = _pending.then((_) async {
      try {
        await ref
            .read(saveLookProvider)(look)
            .timeout(const Duration(seconds: 5));
      } on Object {
        if (generation == _generation) state = LookState(look, failed: true);
      }
    });
  }

  void retry() => select(state.look);
}
