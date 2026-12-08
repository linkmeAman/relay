import 'package:material_ui/material_ui.dart';

import '../tokens/relay_spacing.dart';

/// Shared page shell: app bar, safe area and scrollable padded body.
class RelayScaffold extends StatelessWidget {
  const RelayScaffold({
    super.key,
    required this.title,
    required this.child,
    this.actions,
  });

  final String title;
  final Widget child;
  final List<Widget>? actions;

  @override
  Widget build(BuildContext context) {
    return Scaffold(
      appBar: AppBar(title: Text(title), actions: actions),
      body: SafeArea(
        child: SingleChildScrollView(
          padding: const EdgeInsets.all(RelaySpacing.lg),
          child: child,
        ),
      ),
    );
  }
}
