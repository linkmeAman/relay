import 'package:material_ui/material_ui.dart';

import '../tokens/relay_size.dart';

/// The app bar of `design/11` §4: `surface`, turning `surfaceContainer` on
/// scroll with no shadow (a color change only); a Sora titleLarge title,
/// ellipsized at large text, with an optional labelMedium subtitle such as
/// "@handle" or the connection phase. The automatic back button uses
/// `arrow_back_rounded` with the localized "Back" tooltip.
class RelayAppBar extends StatelessWidget implements PreferredSizeWidget {
  const RelayAppBar({
    super.key,
    this.title,
    this.subtitle,
    this.leading,
    this.actions,
    this.large = false,
  });

  final Widget? title;
  final String? subtitle;
  final Widget? leading;
  final List<Widget>? actions;

  /// A taller bar with a headlineMedium title, for hub screens.
  final bool large;

  @override
  Size get preferredSize =>
      Size.fromHeight(large ? RelaySize.appBarLarge : RelaySize.appBar);

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    final canPop = ModalRoute.of(context)?.canPop ?? false;
    final leading =
        this.leading ??
        (canPop
            ? IconButton(
                tooltip: MaterialLocalizations.of(context).backButtonTooltip,
                icon: const Icon(Icons.arrow_back_rounded),
                onPressed: () => Navigator.maybePop(context),
              )
            : null);
    final title = this.title;
    final subtitle = this.subtitle;
    Widget? heading;
    if (title != null) {
      heading = DefaultTextStyle.merge(
        maxLines: 1,
        overflow: TextOverflow.ellipsis,
        style: large
            ? theme.textTheme.headlineMedium
            : theme.textTheme.titleLarge,
        child: title,
      );
      if (subtitle != null) {
        heading = Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          mainAxisSize: MainAxisSize.min,
          children: [
            heading,
            Text(
              subtitle,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: theme.textTheme.labelMedium?.copyWith(
                color: scheme.onSurfaceVariant,
              ),
            ),
          ],
        );
      }
    }
    return AppBar(
      leading: leading,
      automaticallyImplyLeading: false,
      title: heading,
      actions: actions,
      toolbarHeight: preferredSize.height,
      backgroundColor: WidgetStateColor.resolveWith(
        (states) => states.contains(WidgetState.scrolledUnder)
            ? scheme.surfaceContainer
            : scheme.surface,
      ),
      surfaceTintColor: Colors.transparent,
      shadowColor: Colors.transparent,
      elevation: 0,
      scrolledUnderElevation: 0,
    );
  }
}
