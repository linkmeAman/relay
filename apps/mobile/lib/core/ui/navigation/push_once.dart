import 'package:flutter/widgets.dart';
import 'package:go_router/go_router.dart';

/// Opens the page [name] over the page of [context], once: a second quick tap
/// does nothing.
///
/// The router knows about a push at once, the navigator only a frame later, so
/// both are asked whether the page is still on top.
Future<void> pushOnce(
  BuildContext context,
  String name, {
  Map<String, String> pathParameters = const {},
  Map<String, String> queryParameters = const {},
}) async {
  final router = GoRouter.of(context);
  final route = ModalRoute.of(context);
  if (route != null && !route.isCurrent) return;
  final page = route?.settings;
  if (page is Page<Object?> && page.key != router.state.pageKey) return;
  await router.pushNamed<void>(
    name,
    pathParameters: pathParameters,
    queryParameters: queryParameters,
  );
}
