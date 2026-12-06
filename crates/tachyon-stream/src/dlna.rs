//! Optional lightweight SSDP discovery responder and UPnP ContentDirectory XML helpers.

use std::net::SocketAddr;
use std::sync::Arc;

use tokio::net::UdpSocket;

use crate::engine::StreamEngine;

const SSDP_MULTICAST: &str = "239.255.255.250:1900";
const DLNA_UDN: &str = "uuid:74616368-796f-6e2d-7374-7265616d3031";

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

pub fn build_upnp_device_xml(base_url: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<root xmlns="urn:schemas-upnp-org:device-1-0">
  <specVersion><major>1</major><minor>0</minor></specVersion>
  <device>
    <deviceType>urn:schemas-upnp-org:device:MediaServer:1</deviceType>
    <friendlyName>Tachyon Stream</friendlyName>
    <manufacturer>Tachyon</manufacturer>
    <modelName>tachyon-stream</modelName>
    <modelNumber>0.1.0</modelNumber>
    <UDN>{DLNA_UDN}</UDN>
    <URLBase>{base}</URLBase>
    <serviceList>
      <service>
        <serviceType>urn:schemas-upnp-org:service:ContentDirectory:1</serviceType>
        <serviceId>urn:upnp-org:serviceId:ContentDirectory</serviceId>
        <controlURL>/dlna/ctl</controlURL>
        <eventSubURL>/dlna/evt</eventSubURL>
        <SCPDURL>/dlna/cds.xml</SCPDURL>
      </service>
    </serviceList>
  </device>
</root>"#,
        base = xml_escape(base_url)
    )
}

pub fn build_cds_scpd_xml() -> &'static str {
    r#"<?xml version="1.0" encoding="utf-8"?>
<scpd xmlns="urn:schemas-upnp-org:service-1-0">
  <specVersion><major>1</major><minor>0</minor></specVersion>
  <actionList>
    <action><name>Browse</name></action>
  </actionList>
</scpd>"#
}

pub async fn build_cds_browse_response_xml(engine: &Arc<StreamEngine>, base_url: &str) -> String {
    let items = engine.list_torrents().await;
    let mut didl = String::from(
        r#"&lt;DIDL-Lite xmlns="urn:schemas-upnp-org:metadata-1-0/DIDL-Lite/" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:upnp="urn:schemas-upnp-org:metadata-1-0/upnp/"&gt;"#,
    );
    let mut count = 0usize;
    for t in &items {
        for f in &t.files {
            count += 1;
            let url = format!("{base_url}/play/{}/{}", t.hash, f.id);
            didl.push_str(&format!(
                r#"&lt;item id="{}_{}" parentID="0" restricted="1"&gt;&lt;dc:title&gt;{}&lt;/dc:title&gt;&lt;upnp:class&gt;object.item.videoItem&lt;/upnp:class&gt;&lt;res size="{}" protocolInfo="http-get:*:video/mp4:*"&gt;{}&lt;/res&gt;&lt;/item&gt;"#,
                xml_escape(&t.hash),
                f.id,
                xml_escape(&f.path),
                f.length,
                xml_escape(&url)
            ));
        }
    }
    didl.push_str("&lt;/DIDL-Lite&gt;");

    format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<s:Envelope xmlns:s="http://schemas.xmlsoap.org/soap/envelope/" s:encodingStyle="http://schemas.xmlsoap.org/soap/encoding/">
  <s:Body>
    <u:BrowseResponse xmlns:u="urn:schemas-upnp-org:service:ContentDirectory:1">
      <Result>{didl}</Result>
      <NumberReturned>{count}</NumberReturned>
      <TotalMatches>{count}</TotalMatches>
      <UpdateID>1</UpdateID>
    </u:BrowseResponse>
  </s:Body>
</s:Envelope>"#
    )
}

pub fn spawn_ssdp_responder(http_port: u16, mut shutdown_rx: tokio::sync::watch::Receiver<bool>) {
    tokio::spawn(async move {
        let Ok(sock) = UdpSocket::bind("0.0.0.0:1900").await else {
            return;
        };
        if let Ok(mcast_addr) = SSDP_MULTICAST.parse::<SocketAddr>()
            && let std::net::IpAddr::V4(v4) = mcast_addr.ip()
        {
            let _ = sock.join_multicast_v4(v4, std::net::Ipv4Addr::UNSPECIFIED);
        }
        let mut buf = vec![0u8; 2048];
        loop {
            tokio::select! {
                _ = shutdown_rx.changed() => break,
                res = sock.recv_from(&mut buf) => {
                    let Ok((n, from)) = res else { break };
                    let text = String::from_utf8_lossy(&buf[..n]);
                    if text.contains("M-SEARCH") && (text.contains("ssdp:all") || text.contains("MediaServer:1") || text.contains("ContentDirectory:1")) {
                        let resp = format!(
                            "HTTP/1.1 200 OK\r\nCACHE-CONTROL: max-age=1800\r\nLOCATION: http://127.0.0.1:{http_port}/dlna/device.xml\r\nST: urn:schemas-upnp-org:device:MediaServer:1\r\nUSN: {DLNA_UDN}::urn:schemas-upnp-org:device:MediaServer:1\r\nEXT:\r\n\r\n"
                        );
                        let _ = sock.send_to(resp.as_bytes(), from).await;
                    }
                }
            }
        }
    });
}
