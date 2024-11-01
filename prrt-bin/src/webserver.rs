use actix_files::Files;
use actix_web::{get, App, HttpResponse, HttpServer, Responder};
use yew::prelude::*;
use yew::ServerRenderer;

// TODO: get QUIC to work in here

#[function_component(HelloPrrt)]
fn hello_prrt() -> Html {
    html! {
        <>
            <head>
                <title>{"Yew + Actix Web SSR Demo"}</title>
            </head>
            <body>
                <div>
                    <h1>{"Hello World!"}</h1>
                    <p>{"This is a Yew app rendered on the server with Actix Web."}</p>
                </div>
                <script type="module">
                {r#"
                import init, { main } from './pkg/wasm.js';

                async function run() {
                    await init();
                    main();
                }

                run();
                "#}
            </script>
            </body>
        </>
    }
}

#[get("/")]
async fn index() -> impl Responder {
    let renderer = ServerRenderer::<HelloPrrt>::new();
    let rendered = renderer.render().await;

    let full_html = format!(
        r#"<!DOCTYPE html>
<html lang="en">
{}
</html>"#,
        rendered
    );

    HttpResponse::Ok().content_type("text/html").body(full_html)
}

#[actix_web::main]
async fn main() -> std::io::Result<()> {
    println!("Server running at http://localhost:8080");

    HttpServer::new(|| {
        App::new()
            .service(index)
            .service(Files::new("/pkg", "./pkg").show_files_listing())
    })
    .bind("127.0.0.1:8080")?
    .run()
    .await
}
