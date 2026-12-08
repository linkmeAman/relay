import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../core/l10n/app_localizations.dart';
import '../router/routes.dart';
import '../../features/chat/presentation/screens/chats_screen.dart';
import '../../features/settings/presentation/screens/settings_screen.dart';

/// Signed-in shell: a NavigationBar with the Chats and Settings tabs (UIA-030,
/// UID-017). It lives in `app/` because it composes two features' screens and
/// a feature may not import another feature (UIA-010).
class HomeShell extends StatefulWidget {
  const HomeShell({super.key, this.onSignOut});

  final VoidCallback? onSignOut;

  @override
  State<HomeShell> createState() => _HomeShellState();
}

class _HomeShellState extends State<HomeShell> {
  int _index = 0;

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    return Scaffold(
      appBar: AppBar(
        title: Text(switch (_index) {
          0 => l10n.chatsTitle,
          _ => l10n.settingsTitle,
        }),
      ),
      floatingActionButton: _index == 0
          ? FloatingActionButton(
              tooltip: l10n.actionNewChat,
              onPressed: () => context.goNamed(AppRoutes.newChatName),
              child: const Icon(Icons.chat),
            )
          : null,
      body: SafeArea(
        child: IndexedStack(
          index: _index,
          children: [
            const ChatsScreen(),
            SettingsScreen(onSignOut: widget.onSignOut),
          ],
        ),
      ),
      bottomNavigationBar: NavigationBar(
        selectedIndex: _index,
        onDestinationSelected: (index) => setState(() => _index = index),
        destinations: [
          NavigationDestination(
            icon: const Icon(Icons.chat_bubble_outline),
            selectedIcon: const Icon(Icons.chat_bubble),
            label: l10n.chatsTitle,
          ),
          NavigationDestination(
            icon: const Icon(Icons.settings_outlined),
            selectedIcon: const Icon(Icons.settings),
            label: l10n.settingsTitle,
          ),
        ],
      ),
    );
  }
}
