import 'package:material_ui/material_ui.dart';

/// The info page of one chat.
class ChatInfoScreen extends StatelessWidget {
  const ChatInfoScreen({
    super.key,
    required this.conversationId,
    this.topBanner,
  });

  final String conversationId;
  final Widget? topBanner;

  @override
  Widget build(BuildContext context) => const Scaffold();
}
