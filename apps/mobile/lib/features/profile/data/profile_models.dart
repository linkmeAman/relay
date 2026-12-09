/// The signed-in account as `GET /v1/me` returns it (`design/15` §1).
class Me {
  const Me({required this.userId, required this.handle, required this.email});

  final String userId;
  final String handle;
  final String email;
}
