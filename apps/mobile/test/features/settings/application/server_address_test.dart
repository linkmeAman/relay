import 'package:flutter_test/flutter_test.dart';
import 'package:relay/features/settings/application/server_address.dart';

void main() {
  test('shows host and port when the URL names a port', () {
    expect(serverAddressLabel('http://192.168.1.46:8080'), '192.168.1.46:8080');
    expect(
      serverAddressLabel('https://relay.example.com:8443/'),
      'relay.example.com:8443',
    );
  });

  test('shows the host alone when the port is implicit', () {
    expect(
      serverAddressLabel('https://relay.example.com'),
      'relay.example.com',
    );
  });

  test('brackets an IPv6 host', () {
    expect(serverAddressLabel('http://[::1]:8080'), '[::1]:8080');
  });

  test('no address gives null; a host-less value is shown as given', () {
    expect(serverAddressLabel(null), isNull);
    expect(serverAddressLabel('   '), isNull);
    expect(serverAddressLabel('relay-box'), 'relay-box');
  });
}
