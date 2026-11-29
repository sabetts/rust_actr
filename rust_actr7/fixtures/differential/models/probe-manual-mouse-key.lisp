(clear-all)

(define-model probe-manual-mouse-key
  (sgp :seed (100 0) :v nil :esc t :needs-mouse t
       :epl t :ul nil :trace-detail high)

  (chunk-type probe-goal step)
  (add-dm (start isa probe-goal step start))
  (goal-focus start)

  (p find-button
    =goal>
      isa probe-goal
      step start
    ?manual>
      state free
    ==>
    +visual-location>
      :attended nil
      kind oval
    =goal>
      step move)

  (p click-button
    =goal>
      isa probe-goal
      step move
    =visual-location>
    ?visual>
      state free
    ?manual>
      state free
    ==>
    +visual>
      cmd move-attention
      screen-pos =visual-location
    +manual>
      cmd move-cursor
      loc =visual-location
    =goal>
      step press)

  (p press-button
    =goal>
      isa probe-goal
      step press
    ?manual>
      state free
    ==>
    +manual>
      cmd click-mouse
    =goal>
      step wait)

  (p type-button
    =goal>
      isa probe-goal
      step wait
    ?manual>
      state free
    ==>
    +manual>
      cmd press-key
      key "b"
    =goal>
      step typed)

  (p find-button-again
    =goal>
      isa probe-goal
      step typed
    ?manual>
      state free
    ==>
    +visual-location>
      :attended nil
      kind oval
    =goal>
      step move-again)

  (p click-button-again
    =goal>
      isa probe-goal
      step move-again
    =visual-location>
    ?visual>
      state free
    ?manual>
      state free
    ==>
    +visual>
      cmd move-attention
      screen-pos =visual-location
    +manual>
      cmd move-cursor
      loc =visual-location
    =goal>
      step press-again)

  (p press-button-again
    =goal>
      isa probe-goal
      step press-again
    ?manual>
      state free
    ==>
    +manual>
      cmd click-mouse
    =goal>
      step wait-again)

  (p type-button-again
    =goal>
      isa probe-goal
      step wait-again
    ?manual>
      state free
    ==>
    +manual>
      cmd press-key
      key "b"
    =goal>
      step typed-again)

  (p finish
    =goal>
      isa probe-goal
      step typed-again
    ?manual>
      state free
    ==>
    =goal>
      step done))
